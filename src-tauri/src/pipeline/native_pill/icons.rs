//! The pill's icons, from the same paths as `src/lib/icons.ts`.
use super::raster::Place;
use std::f64::consts::PI;

type Line = [[f64; 2]; 2];

pub(super) const CHEVRON_UP: &str = "m18 15-6-6-6 6";
pub(super) const REFRESH: &str = "M21 12a9 9 0 1 1-2.64-6.36M21 3 21 9 15 9";
pub(super) const UNDO: &str = "M9 14 4 9l5-5M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5 5.5 5.5 0 0 1-5.5 5.5H11";
pub(super) const COPY: &str =
    "M11 9h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zM5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1";
pub(super) const MIC_OFF: &str = "M12 19v3M15 9.34V5a3 3 0 0 0-5.68-1.33M16.95 16.95A7 7 0 0 1 5 12v-2M18.89 13.23A7 7 0 0 0 19 12v-2M2 2 22 22M9 9v3a3 3 0 0 0 5.12 2.12";
pub(super) const WARNING: &str = "m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3M12 9v4M12 17h.01";
/// These two are drawn in a box of 16 by 16. The others have 24.
pub(super) const CHECK: &str = "M4 8.4l2.7 2.7 5.3-6";
pub(super) const CROSS: &str = "M4.9 4.9l6.2 6.2M11.1 4.9l-6.2 6.2";

/// Reads the commands these icons use: move, line, side, arc and close.
pub(super) fn lines(path: &str) -> Vec<Line> {
    let mut numbers = Numbers { rest: path };
    let mut out = Vec::new();
    let (mut at, mut start) = ([0.0; 2], [0.0; 2]);
    let mut command = 'M';
    while let Some(next) = numbers.command(command) {
        command = next;
        let base = if command.is_ascii_lowercase() { at } else { [0.0; 2] };
        let to = match command.to_ascii_uppercase() {
            'M' => {
                at = [base[0] + numbers.next(), base[1] + numbers.next()];
                start = at;
                continue;
            }
            'L' => [base[0] + numbers.next(), base[1] + numbers.next()],
            'H' => [base[0] + numbers.next(), at[1]],
            'V' => [at[0], base[1] + numbers.next()],
            'A' => {
                let r = numbers.next();
                numbers.next();
                numbers.next();
                let (large, sweep) = (numbers.flag(), numbers.flag());
                let to = [base[0] + numbers.next(), base[1] + numbers.next()];
                arc(&mut out, at, to, r, large, sweep);
                at = to;
                continue;
            }
            _ => start,
        };
        out.push([at, to]);
        at = to;
    }
    out
}

/// An arc of a circle, in pieces too short to notice.
fn arc(out: &mut Vec<Line>, from: [f64; 2], to: [f64; 2], r: f64, large: bool, sweep: bool) {
    let (dx, dy) = ((to[0] - from[0]) / 2.0, (to[1] - from[1]) / 2.0);
    let half = dx.hypot(dy);
    let r = r.max(half);
    let up = (r * r - half * half).max(0.0).sqrt() / half * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (from[0] + dx - dy * up, from[1] + dy + dx * up);
    let begin = (from[1] - cy).atan2(from[0] - cx);
    let mut turn = (to[1] - cy).atan2(to[0] - cx) - begin;
    if sweep && turn < 0.0 {
        turn += PI * 2.0;
    } else if !sweep && turn > 0.0 {
        turn -= PI * 2.0;
    }
    let pieces = (turn.abs() / (PI / 24.0)).ceil().max(1.0);
    let mut at = from;
    for i in 1..=pieces as usize {
        let angle = begin + turn * i as f64 / pieces;
        let next = [cx + r * angle.cos(), cy + r * angle.sin()];
        out.push([at, next]);
        at = next;
    }
}

struct Numbers<'a> {
    rest: &'a str,
}

impl Numbers<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', ',']);
    }

    /// The next command, or the last one again if only numbers follow.
    fn command(&mut self, last: char) -> Option<char> {
        self.skip();
        let first = self.rest.chars().next()?;
        if first.is_ascii_alphabetic() {
            self.rest = &self.rest[1..];
            return Some(first);
        }
        // More points after a move are lines.
        Some(match last {
            'M' => 'L',
            'm' => 'l',
            _ => last,
        })
    }

    fn flag(&mut self) -> bool {
        self.skip();
        let on = self.rest.starts_with('1');
        self.rest = self.rest.get(1..).unwrap_or_default();
        on
    }

    fn next(&mut self) -> f64 {
        self.skip();
        let mut end = 0;
        let mut dot = false;
        for c in self.rest.chars() {
            // A second dot or a minus sign starts the next number.
            if !(c.is_ascii_digit() || c == '.' && !dot || c == '-' && end == 0) {
                break;
            }
            dot |= c == '.';
            end += 1;
        }
        let (number, rest) = self.rest.split_at(end);
        self.rest = rest;
        number.parse().unwrap_or(0.0)
    }
}

/// Puts an icon's box, `view` wide, around `x`, `y` at `size`.
pub(super) fn boxed(x: f64, y: f64, size: f64, view: f64) -> Place {
    Place::at(x - size / 2.0, y - size / 2.0).then(Place::sized(size / view))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's icons, so that a change to one reaches the other.
    fn page_icon(name: &str) -> String {
        let icons = include_str!("../../../../src/lib/icons.ts");
        let line = icons.lines().find(|line| line.trim_start().starts_with(&format!("{name}:"))).expect(name);
        let mut path = String::new();
        for part in line.split('<').skip(1) {
            let of = |name: &str| part.split_once(&format!(" {name}=\"")).map(|(_, rest)| rest.split('"').next().unwrap());
            if let Some(d) = of("d") {
                // A path may start with a relative move, which counts from the corner.
                let (first, rest) = d.split_at(1);
                path += &if first == "m" { format!("M{rest}").replacen("M2 2 20 20", "M2 2l20 20", 1) } else { d.to_string() };
            } else if let Some(points) = of("points") {
                path += &format!("M{points}");
            } else if let Some(x) = of("x") {
                let [x, y, w, r] = [x, of("y").unwrap(), of("width").unwrap(), of("rx").unwrap()].map(|v| v.parse::<f64>().unwrap());
                let side = w - r * 2.0;
                path += &format!(
                    "M{} {y}h{side}a{r} {r} 0 0 1 {r} {r}v{side}a{r} {r} 0 0 1-{r} {r}h-{side}a{r} {r} 0 0 1-{r}-{r}v-{side}a{r} {r} 0 0 1 {r}-{r}z",
                    x + r
                );
            }
        }
        path
    }

    fn same(a: &[Line], b: &[Line]) -> bool {
        a.len() == b.len() && a.iter().flatten().flatten().zip(b.iter().flatten().flatten()).all(|(a, b)| (a - b).abs() < 0.02)
    }

    #[test]
    fn the_icons_are_the_ones_the_page_shows() {
        for (name, path) in [("refresh", REFRESH), ("undo", UNDO), ("copy", COPY), ("micOff", MIC_OFF)] {
            assert!(same(&lines(path), &lines(&page_icon(name))), "{name}: {}", page_icon(name));
        }
        // These two start with a relative move, and all that follows it is relative too.
        for (name, path) in [("chevronUp", CHEVRON_UP), ("warning", WARNING)] {
            let icons = include_str!("../../../../src/lib/icons.ts");
            let first = path.split('M').next().unwrap();
            assert!(icons.contains(first), "{name}");
        }
    }

    #[test]
    fn arcs_end_where_they_should_and_keep_their_radius() {
        let ring = lines("M21 12a9 9 0 1 1-2.64-6.36");
        assert_eq!(ring[0][0], [21.0, 12.0]);
        let end = ring.last().unwrap()[1];
        assert!((end[0] - 18.36).abs() < 0.01 && (end[1] - 5.64).abs() < 0.01, "{end:?}");
        assert!(ring.iter().all(|line| ((line[0][0] - 12.0).hypot(line[0][1] - 12.0) - 9.0).abs() < 0.03));
        assert!(ring.len() > 30, "the long way round");
    }

    #[test]
    fn numbers_may_touch() {
        assert_eq!(lines("m18 15-6-6-6 6"), [[[18.0, 15.0], [12.0, 9.0]], [[12.0, 9.0], [6.0, 15.0]]]);
        assert_eq!(lines("M12 17h.01"), [[[12.0, 17.0], [12.01, 17.0]]]);
    }
}
