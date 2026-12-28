//! Turns the raw device names the audio backend lists into choices a person can read.
//!
//! ALSA lists every PCM it can open for capture: sound servers, rate converters, and several routes to the same
//! card. Only one entry per sound card is a microphone someone would pick. The rest stay reachable, marked `system`.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MicrophoneChoice {
    /// What `microphone_device` stores. Never changed, so a device saved by an older version keeps working.
    pub id: String,
    pub name: String,
    /// Plumbing rather than a microphone. Hidden unless it is in use or someone asks to see everything.
    pub system: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MicrophoneChoices {
    pub devices: Vec<MicrophoneChoice>,
    /// The microphone the system default points at right now, when the platform says.
    pub default_name: Option<String>,
}

pub fn list() -> MicrophoneChoices {
    let names = super::audio::list_input_devices();
    #[cfg(target_os = "linux")]
    return MicrophoneChoices {
        devices: describe_alsa(&names, &std::fs::read_to_string("/proc/asound/cards").unwrap_or_default()),
        default_name: default_source_name(),
    };
    #[cfg(not(target_os = "linux"))]
    MicrophoneChoices {
        devices: names.into_iter().map(|name| MicrophoneChoice { id: name.clone(), name, system: false }).collect(),
        default_name: super::audio::default_input_device_name(),
    }
}

/// `(id, name)` for each card, from lines like ` 4 [Desk           ]: USB-Audio - Desk Mic`.
#[cfg(any(target_os = "linux", test))]
fn alsa_cards(cards: &str) -> Vec<(String, String)> {
    let found: Vec<(String, String)> = cards
        .lines()
        .filter_map(|line| {
            let (head, rest) = line.split_once("]:")?;
            let id = head.split_once('[')?.1.trim().to_owned();
            let (driver, name) = rest.split_once(" - ")?;
            let built_in = driver.trim().starts_with("HDA") || driver.trim().starts_with("sof-");
            let name = if built_in { "Built-in audio" } else { name.trim() };
            (!id.is_empty()).then(|| (id, name.to_owned()))
        })
        .collect();
    found
        .iter()
        .map(|(id, name)| {
            let twice = found.iter().filter(|(_, other)| other == name).count() > 1;
            (id.clone(), if twice { format!("{name} ({id})") } else { name.clone() })
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn card_of(id: &str) -> Option<&str> {
    let card = id.split_once("CARD=")?.1.split(',').next()?;
    (!card.is_empty()).then_some(card)
}

/// Which of a card's entries stands for the card. `sysdefault` converts formats and shares the device.
#[cfg(any(target_os = "linux", test))]
fn route_rank(id: &str) -> usize {
    const ROUTES: [&str; 5] = ["sysdefault", "plughw", "dsnoop", "front", "hw"];
    let route = id.split(':').next().unwrap_or(id);
    ROUTES.iter().position(|known| *known == route).unwrap_or(ROUTES.len())
}

#[cfg(any(target_os = "linux", test))]
fn describe_alsa(names: &[String], cards: &str) -> Vec<MicrophoneChoice> {
    let cards = alsa_cards(cards);
    let card_name = |card: &str| cards.iter().find(|(id, _)| id == card).map_or_else(|| card.to_owned(), |(_, name)| name.clone());
    let mut choices: Vec<MicrophoneChoice> = Vec::with_capacity(names.len());
    for id in names {
        if choices.iter().any(|choice| choice.id == *id) {
            continue;
        }
        let route = id.split(':').next().unwrap_or(id);
        let (name, system) = match card_of(id) {
            Some(card) => {
                let best = names.iter().filter(|other| card_of(other) == Some(card)).min_by_key(|other| route_rank(other));
                if best == Some(id) {
                    (card_name(card), false)
                } else {
                    let channels = match route {
                        "front" => "front channels".to_owned(),
                        "sysdefault" | "plughw" => "converted".to_owned(),
                        "hw" => "direct".to_owned(),
                        "iec958" => "digital".to_owned(),
                        _ => match route.strip_prefix("surround") {
                            Some(layout) if layout.len() == 2 => format!("surround {}.{}", &layout[..1], &layout[1..]),
                            _ => route.to_owned(),
                        },
                    };
                    (format!("{}, {channels}", card_name(card)), true)
                }
            }
            None => {
                let name = match route {
                    "default" => "ALSA default",
                    "sysdefault" => "ALSA hardware default",
                    "pipewire" => "PipeWire",
                    "pulse" => "PulseAudio",
                    "jack" => "JACK",
                    "oss" => "Open Sound System",
                    other => other,
                };
                (name.to_owned(), true)
            }
        };
        choices.push(MicrophoneChoice { id: id.clone(), name, system });
    }
    // Microphones first, each group in the order ALSA listed it.
    choices.sort_by_key(|choice| choice.system);
    choices
}

#[cfg(target_os = "linux")]
fn default_source_name() -> Option<String> {
    let output = std::process::Command::new("wpctl").args(["inspect", "@DEFAULT_AUDIO_SOURCE@"]).output().ok()?;
    output.status.success().then(|| parse_default_source(&String::from_utf8_lossy(&output.stdout))).flatten()
}

/// The card's own name reads better than PipeWire's description, which ends in the channel layout.
#[cfg(any(target_os = "linux", test))]
fn parse_default_source(inspect: &str) -> Option<String> {
    let property = |key: &str| {
        inspect.lines().find_map(|line| {
            let (name, value) = line.trim_start_matches([' ', '*']).split_once(" = ")?;
            let value = value.trim().trim_matches('"').trim();
            (name.trim() == key && !value.is_empty()).then(|| value.to_owned())
        })
    };
    property("node.nick").or_else(|| property("node.description"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: &str = " 2 [Generic        ]: HDA-Intel - HD-Audio Generic\n                      HD-Audio Generic at 0xf7000000 irq 30\n 3 [Generic_1      ]: HDA-Intel - HD-Audio Generic\n                      HD-Audio Generic at 0xf7010000 irq 31\n 4 [Desk           ]: USB-Audio - Desk Mic\n                      Example Desk Mic at usb-0000:00:14.0-1, full speed\n";

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn shows_one_entry_per_card_and_marks_the_rest_as_system() {
        let listed = names(&[
            "jack", "pipewire", "pulse", "default", "sysdefault:CARD=Generic_1", "front:CARD=Generic_1,DEV=0",
            "surround40:CARD=Generic_1,DEV=0", "surround51:CARD=Generic_1,DEV=0", "surround71:CARD=Generic_1,DEV=0",
            "sysdefault:CARD=Desk", "front:CARD=Desk,DEV=0",
        ]);
        let choices = describe_alsa(&listed, CARDS);
        assert_eq!(choices.len(), listed.len(), "every device stays reachable");
        let shown: Vec<_> = choices.iter().filter(|choice| !choice.system).map(|choice| (choice.id.as_str(), choice.name.as_str())).collect();
        assert_eq!(shown, [("sysdefault:CARD=Generic_1", "Built-in audio (Generic_1)"), ("sysdefault:CARD=Desk", "Desk Mic")]);
        let hidden = |id: &str| choices.iter().find(|choice| choice.id == id).map(|choice| choice.name.clone());
        assert_eq!(hidden("front:CARD=Desk,DEV=0").as_deref(), Some("Desk Mic, front channels"));
        assert_eq!(hidden("surround51:CARD=Generic_1,DEV=0").as_deref(), Some("Built-in audio (Generic_1), surround 5.1"));
        assert_eq!(hidden("pipewire").as_deref(), Some("PipeWire"));
    }

    #[test]
    fn a_card_without_the_usual_route_is_still_shown() {
        let choices = describe_alsa(&names(&["pulse", "hw:CARD=Desk,DEV=0", "front:CARD=Desk,DEV=0"]), CARDS);
        let shown: Vec<_> = choices.iter().filter(|choice| !choice.system).map(|choice| choice.id.as_str()).collect();
        assert_eq!(shown, ["front:CARD=Desk,DEV=0"]);
        // A card the kernel no longer lists falls back to its id.
        assert_eq!(describe_alsa(&names(&["sysdefault:CARD=Gone"]), CARDS)[0].name, "Gone");
    }

    #[test]
    fn reads_the_default_source_name() {
        let inspect = "id 52, type PipeWire:Interface:Node\n  * node.description = \"Desk Mic Analog Stereo\"\n  * node.nick = \"Desk Mic\"\n";
        assert_eq!(parse_default_source(inspect).as_deref(), Some("Desk Mic"));
        assert_eq!(parse_default_source("  * node.description = \"Headset\"").as_deref(), Some("Headset"));
        assert_eq!(parse_default_source("nothing"), None);
    }
}
