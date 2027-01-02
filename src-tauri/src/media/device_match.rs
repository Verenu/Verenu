
pub const SCORE_NONE: u8 = 0;
pub const SCORE_CONTAINS: u8 = 1;
pub const SCORE_NORMALIZED: u8 = 2;
pub const SCORE_CASEFOLD: u8 = 3;
pub const SCORE_EXACT: u8 = 4;

const ROLE_PREFIXES: &[&str] = &[
    "headset microphone",
    "headset mic",
    "microphone array",
    "microphone",
    "headphones",
    "headset",
    "line in",
    "line",
    "mic",
];

const GENERIC_NORMALIZED: &[&str] = &[
    "usb audio device",
    "usb audio",
    "generic usb audio",
    "microphone",
    "headset",
    "headphones",
    "realtek audio",
    "high definition audio device",
    "microsoft sound mapper",
    "primary sound capture driver",
];

pub fn best_score_against(desired: &str, candidates: &[&str]) -> u8 {
    candidates
        .iter()
        .map(|candidate| device_name_match_score(candidate, desired))
        .max()
        .unwrap_or(SCORE_NONE)
}

pub fn best_match<T>(scored: impl Iterator<Item = (u8, T)>) -> Option<T> {
    let (mut best, mut best_score) = (None, SCORE_NONE);
    for (score, item) in scored {
        if score > best_score {
            (best, best_score) = (Some(item), score);
            if score == SCORE_EXACT {
                break;
            }
        }
    }
    best
}

pub fn device_name_match_score(candidate: &str, desired: &str) -> u8 {
    if candidate == desired {
        return SCORE_EXACT;
    }
    if candidate.eq_ignore_ascii_case(desired) {
        return SCORE_CASEFOLD;
    }
    let nc = normalize_device_name(candidate);
    let nd = normalize_device_name(desired);
    if nc.is_empty() || nd.is_empty() {
        return SCORE_NONE;
    }
    if nc == nd {
        return SCORE_NORMALIZED;
    }
    if GENERIC_NORMALIZED.contains(&nc.as_str()) || GENERIC_NORMALIZED.contains(&nd.as_str()) {
        return SCORE_NONE;
    }
    let (shorter, longer) = if nc.len() <= nd.len() {
        (&nc, &nd)
    } else {
        (&nd, &nc)
    };
    if shorter.chars().count() >= 6 && longer.contains(shorter.as_str()) {
        return SCORE_CONTAINS;
    }
    SCORE_NONE
}

fn normalize_device_name(name: &str) -> String {
    let collapsed = name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let stripped = strip_instance_suffix(&collapsed);
    unwrap_role_wrapper(stripped).to_string()
}

fn strip_instance_suffix(s: &str) -> &str {
    if !s.ends_with(')') {
        return s;
    }
    if let Some(open) = s.rfind(" (") {
        let inner = &s[open + 2..s.len() - 1];
        if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            return &s[..open];
        }
    }
    s
}

fn unwrap_role_wrapper(s: &str) -> &str {
    for prefix in ROLE_PREFIXES {
        if let Some(rest) = s.strip_prefix(prefix) {
            let rest = rest.trim();
            if rest.starts_with('(') && rest.ends_with(')') && rest.len() >= 3 {
                return rest[1..rest.len() - 1].trim();
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_match_across_backends_without_joining_distinct_microphones() {
        for (candidate, desired, score) in [
            ("Microphone (Yeti Nano)", "Microphone (Yeti Nano)", SCORE_EXACT),
            ("Yeti Nano", "yeti nano", SCORE_CASEFOLD),
            ("Microphone (Yeti Nano)", "Yeti Nano", SCORE_NORMALIZED),
            ("Headset Microphone (Jabra Evolve 75) (2)", "Microphone (Jabra Evolve 75)", SCORE_NORMALIZED),
            ("Headset (WH-1000XM5 Hands-Free AG Audio)", "WH-1000XM5", SCORE_CONTAINS),
            ("Microphone (USB Audio Device)", "Microphone (Other USB Audio Device)", SCORE_NONE),
            ("Microphone (Yeti Nano)", "Microphone (Elgato Wave:3)", SCORE_NONE),
            ("Microphone (Yeti Nano)", "Shure MV7", SCORE_NONE),
        ] {
            assert_eq!(device_name_match_score(candidate, desired), score, "{candidate} / {desired}");
        }
    }
}
