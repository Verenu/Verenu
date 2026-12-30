//! Paints the few shapes the pill is made of into a small bitmap: rounded boxes,
//! round strokes, letters and the odd emoji. The same on every system, so the pill
//! looks the same on every system, and too little code to be worth a graphics library.

pub(super) type Rgb = [f64; 3];

/// Colors are straight, from 0 to 255. `alpha` is from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Paint {
    pub(super) color: Rgb,
    pub(super) alpha: f64,
}

impl Paint {
    pub(super) fn solid(color: Rgb) -> Self {
        Self { color, alpha: 1.0 }
    }

    pub(super) fn faded(self, by: f64) -> Self {
        Self { alpha: self.alpha * by, ..self }
    }
}

/// A move, a turn and one size for both directions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    cos: f64,
    sin: f64,
    x: f64,
    y: f64,
}

impl Place {
    pub(super) const HERE: Self = Self { cos: 1.0, sin: 0.0, x: 0.0, y: 0.0 };

    pub(super) fn at(x: f64, y: f64) -> Self {
        Self { x, y, ..Self::HERE }
    }

    /// Turns and resizes around the point `x`, `y`.
    pub(super) fn around(x: f64, y: f64, angle: f64, size: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        let (cos, sin) = (cos * size, sin * size);
        Self { cos, sin, x: x - cos * x + sin * y, y: y - sin * x - cos * y }
    }

    pub(super) fn sized(size: f64) -> Self {
        Self { cos: size, ..Self::HERE }
    }

    /// `inner` happens first.
    pub(super) fn then(self, inner: Self) -> Self {
        let [x, y] = self.map([inner.x, inner.y]);
        Self {
            cos: self.cos * inner.cos - self.sin * inner.sin,
            sin: self.sin * inner.cos + self.cos * inner.sin,
            x,
            y,
        }
    }

    pub(super) fn map(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [self.cos * x - self.sin * y + self.x, self.sin * x + self.cos * y + self.y]
    }

    pub(super) fn size(&self) -> f64 {
        self.cos.hypot(self.sin)
    }

    fn back(&self) -> Self {
        let square = self.cos * self.cos + self.sin * self.sin;
        let (cos, sin) = (self.cos / square, -self.sin / square);
        Self { cos, sin, x: -(cos * self.x - sin * self.y), y: -(sin * self.x + cos * self.y) }
    }
}

/// A box with round corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Round {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) r: f64,
}

impl Round {
    pub(super) fn circle(x: f64, y: f64, r: f64) -> Self {
        Self { x: x - r, y: y - r, w: r * 2.0, h: r * 2.0, r }
    }

    pub(super) fn grown(&self, by: f64) -> Self {
        Self { x: self.x - by, y: self.y - by, w: self.w + by * 2.0, h: self.h + by * 2.0, r: (self.r + by).max(0.0) }
    }

    /// How far a point is outside, or inside if it is negative.
    fn distance(&self, [x, y]: [f64; 2]) -> f64 {
        let (hw, hh) = (self.w / 2.0, self.h / 2.0);
        let r = self.r.min(hw).min(hh).max(0.0);
        let dx = (x - self.x - hw).abs() - hw + r;
        let dy = (y - self.y - hh).abs() - hh + r;
        if dx <= 0.0 || dy <= 0.0 {
            return dx.max(dy) - r;
        }
        dx.hypot(dy) - r
    }
}

/// A round box as the pixels see it.
struct Placed {
    shape: Round,
    back: Place,
    size: f64,
}

impl Placed {
    fn new(place: Place, shape: Round) -> Self {
        Self { shape, back: place.back(), size: place.size() }
    }

    fn distance(&self, x: f64, y: f64) -> f64 {
        self.shape.distance(self.back.map([x, y])) * self.size
    }
}

/// Left, top, right and bottom, in pixels. Right and bottom are not part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

impl Area {
    pub(super) const NONE: Self = Self { left: i32::MAX, top: i32::MAX, right: i32::MIN, bottom: i32::MIN };

    pub(super) fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub(super) fn with(self, other: Self) -> Self {
        if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn around(points: impl Iterator<Item = [f64; 2]>, reach: f64) -> Self {
        points.fold(Self::NONE, |area, [x, y]| {
            area.with(Self {
                left: (x - reach).floor() as i32,
                top: (y - reach).floor() as i32,
                right: (x + reach).ceil() as i32,
                bottom: (y + reach).ceil() as i32,
            })
        })
    }
}

/// Premultiplied blue, green, red and alpha, which is what all three systems take.
pub(super) struct Canvas {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixels: Vec<u8>,
    clip: Option<Placed>,
    /// What has been painted since the last `clear`.
    painted: Area,
    /// Reused for every line of text.
    cover: Vec<f32>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![0; width * height * 4], clip: None, painted: Area::NONE, cover: Vec::new() }
    }

    /// Wipes what the last frame painted, and returns where that was.
    pub(super) fn clear(&mut self) -> Area {
        let area = std::mem::replace(&mut self.painted, Area::NONE);
        if !area.is_empty() {
            for row in self.pixels.chunks_exact_mut(self.width * 4).take(area.bottom as usize).skip(area.top as usize) {
                row[area.left as usize * 4..area.right as usize * 4].fill(0);
            }
        }
        self.clip = None;
        area
    }

    pub(super) fn painted(&self) -> Area {
        self.painted
    }

    pub(super) fn clip(&mut self, place: Place, shape: Round) {
        self.clip = Some(Placed::new(place, shape));
    }

    pub(super) fn unclip(&mut self) {
        self.clip = None;
    }

    fn within(&mut self, area: Area) -> Area {
        let area = Area {
            left: area.left.max(0),
            top: area.top.max(0),
            right: area.right.min(self.width as i32),
            bottom: area.bottom.min(self.height as i32),
        };
        self.painted = self.painted.with(area);
        area
    }

    /// `cover` says how much of the pixel around a point is inside the shape.
    fn shape(&mut self, area: Area, paint: Paint, cover: impl Fn(f64, f64) -> f64) {
        let area = self.within(area);
        if area.is_empty() {
            return;
        }
        let clip = self.clip.take();
        for y in area.top..area.bottom {
            let row = &mut self.pixels[(y as usize * self.width + area.left as usize) * 4..];
            for (x, pixel) in (area.left..area.right).zip(row.as_chunks_mut::<4>().0) {
                let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let mut covered = cover(cx, cy);
                if covered <= 0.0 {
                    continue;
                }
                if let Some(clip) = &clip {
                    covered *= (0.5 - clip.distance(cx, cy)).clamp(0.0, 1.0);
                }
                blend(pixel, paint, covered);
            }
        }
        self.clip = clip;
    }

    pub(super) fn fill(&mut self, place: Place, shape: Round, paint: Paint) {
        let placed = Placed::new(place, shape);
        self.shape(corners(place, shape, 1.0), paint, |x, y| (0.5 - placed.distance(x, y)).clamp(0.0, 1.0));
    }

    /// The outline of a round box, `width` wide and centred on its side.
    pub(super) fn outline(&mut self, place: Place, shape: Round, width: f64, paint: Paint) {
        let placed = Placed::new(place, shape);
        let half = width * place.size() / 2.0;
        self.shape(corners(place, shape, half + 1.0), paint, |x, y| band(placed.distance(x, y).abs(), half));
    }

    /// Lines with round ends and corners. Together they are one shape, so nothing shows where they cross.
    pub(super) fn strokes(&mut self, place: Place, lines: &[[[f64; 2]; 2]], width: f64, paint: Paint) {
        let lines: Vec<_> = lines.iter().map(|line| line.map(|point| place.map(point))).collect();
        let half = width * place.size() / 2.0;
        let area = Area::around(lines.iter().flatten().copied(), half + 1.0);
        self.shape(area, paint, |x, y| {
            let nearest = lines.iter().map(|line| to_line(*line, x, y)).fold(f64::INFINITY, f64::min);
            band(nearest, half)
        });
    }

    /// Closed outlines made of straight pieces, like letters. `weight` can strengthen their edges.
    pub(super) fn letters(&mut self, place: Place, lines: &[[[f32; 2]; 2]], paint: Paint, weight: impl Fn(f32) -> f32) {
        let map = |[x, y]: [f32; 2]| place.map([f64::from(x), f64::from(y)]);
        let whole = Area::around(lines.iter().flatten().map(|point| map(*point)), 1.0);
        let area = self.within(whole);
        if area.is_empty() {
            return;
        }
        // Clipped on the left, a letter would lose the edges that fill what is right of them.
        let (left, width) = (whole.left, (whole.right - whole.left) as usize + 1);
        let height = (area.bottom - area.top) as usize;
        self.cover.clear();
        self.cover.resize(width * height, 0.0);
        for line in lines {
            let [from, to] = line.map(|point| {
                let [x, y] = map(point);
                [(x - f64::from(left)) as f32, (y - f64::from(area.top)) as f32]
            });
            edge(&mut self.cover, width, height, from, to);
        }
        let cover = std::mem::take(&mut self.cover);
        let clip = self.clip.take();
        for (row, y) in cover.chunks_exact(width).zip(area.top..) {
            let mut sum = 0.0;
            for (change, x) in row.iter().zip(left..) {
                sum += change;
                let covered = sum.abs().min(1.0);
                if covered < 0.004 || x < area.left || x >= area.right {
                    continue;
                }
                let mut covered = f64::from(weight(covered));
                if let Some(clip) = &clip {
                    covered *= (0.5 - clip.distance(f64::from(x) + 0.5, f64::from(y) + 0.5)).clamp(0.0, 1.0);
                }
                let at = (y as usize * self.width + x as usize) * 4;
                blend(&mut self.pixels[at..at + 4], paint, covered);
            }
        }
        self.clip = clip;
        self.cover = cover;
    }

    /// A picture in this canvas's own format, with its corner on a whole pixel.
    pub(super) fn picture(&mut self, [left, top]: [i32; 2], width: usize, pixels: &[u8], alpha: f64) {
        if width == 0 {
            return;
        }
        let height = pixels.len() / 4 / width;
        let area = self.within(Area { left, top, right: left + width as i32, bottom: top + height as i32 });
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let from = ((y - top) as usize * width + (x - left) as usize) * 4;
                let covered = self.clip.as_ref().map_or(1.0, |clip| (0.5 - clip.distance(f64::from(x) + 0.5, f64::from(y) + 0.5)).clamp(0.0, 1.0));
                let share = alpha * covered;
                let left = 1.0 - f64::from(pixels[from + 3]) / 255.0 * share;
                let at = (y as usize * self.width + x as usize) * 4;
                for (to, from) in self.pixels[at..at + 4].iter_mut().zip(&pixels[from..from + 4]) {
                    *to = (f64::from(*from) * share + f64::from(*to) * left).round().min(255.0) as u8;
                }
            }
        }
    }

    /// Fades everything that has been painted.
    pub(super) fn fade(&mut self, alpha: f64) {
        let area = self.painted;
        if alpha >= 1.0 || area.is_empty() {
            return;
        }
        let share = (alpha.max(0.0) * 256.0).round() as u32;
        for row in self.pixels.chunks_exact_mut(self.width * 4).take(area.bottom as usize).skip(area.top as usize) {
            for value in &mut row[area.left as usize * 4..area.right as usize * 4] {
                *value = ((u32::from(*value) * share + 128) >> 8) as u8;
            }
        }
    }
}

fn corners(place: Place, Round { x, y, w, h, .. }: Round, reach: f64) -> Area {
    Area::around([[x, y], [x + w, y], [x, y + h], [x + w, y + h]].into_iter().map(|point| place.map(point)), reach)
}

/// How much a band covers of a pixel this far from its middle.
fn band(away: f64, half: f64) -> f64 {
    (half - away + 0.5).clamp(0.0, 1.0) - (-half - away + 0.5).clamp(0.0, 1.0)
}

fn to_line([[ax, ay], [bx, by]]: [[f64; 2]; 2], x: f64, y: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let square = dx * dx + dy * dy;
    let along = if square > 0.0 { (((x - ax) * dx + (y - ay) * dy) / square).clamp(0.0, 1.0) } else { 0.0 };
    (x - ax - along * dx).hypot(y - ay - along * dy)
}

fn blend(pixel: &mut [u8], Paint { color: [r, g, b], alpha }: Paint, covered: f64) {
    let alpha = alpha * covered;
    if alpha <= 0.0 {
        return;
    }
    for (value, color) in pixel.iter_mut().zip([b, g, r, 255.0]) {
        *value = (color * alpha + f64::from(*value) * (1.0 - alpha)).round() as u8;
    }
}

/// Adds one side of an outline to `cover`. Each cell then holds by how much the
/// covered share changes from the pixel left of it.
fn edge(cover: &mut [f32], width: usize, height: usize, from: [f32; 2], to: [f32; 2]) {
    if from[1] == to[1] {
        return;
    }
    let (direction, [x0, y0], [x1, y1]) = if from[1] < to[1] { (1.0, from, to) } else { (-1.0, to, from) };
    let slope = (x1 - x0) / (y1 - y0);
    let mut x = if y0 < 0.0 { x0 - y0 * slope } else { x0 };
    for row in y0.max(0.0) as usize..height.min(y1.max(0.0).ceil() as usize) {
        let start = row * width;
        let dy = (row as f32 + 1.0).min(y1) - (row as f32).max(y0);
        let next = x + slope * dy;
        let d = dy * direction;
        let (left, right) = if x < next { (x, next) } else { (next, x) };
        let first = left.floor();
        let i = (first.max(0.0) as usize).min(width - 1);
        let last = right.ceil();
        let end = last as usize;
        let mut add = |at: usize, value: f32| {
            if let Some(cell) = cover.get_mut(start + at).filter(|_| at < width) {
                *cell += value;
            }
        };
        if end <= i + 1 {
            let middle = 0.5 * (x + next) - first;
            add(i, d * (1.0 - middle));
            add(i + 1, d * middle);
        } else {
            let share = (right - left).recip();
            let start_part = left - first;
            let a0 = 0.5 * share * (1.0 - start_part) * (1.0 - start_part);
            let end_part = right - last + 1.0;
            let am = 0.5 * share * end_part * end_part;
            add(i, d * a0);
            if end == i + 2 {
                add(i + 1, d * (1.0 - a0 - am));
            } else {
                let a1 = share * (1.5 - start_part);
                add(i + 1, d * (a1 - a0));
                (i + 2..end - 1).for_each(|at| add(at, d * share));
                let a2 = a1 + (end - i - 3) as f32 * share;
                add(end - 1, d * (1.0 - a2 - am));
            }
            add(end, d * am);
        }
        x = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Paint = Paint { color: [255.0, 0.0, 0.0], alpha: 1.0 };

    fn alpha(canvas: &Canvas, x: usize, y: usize) -> u8 {
        canvas.pixels[(y * canvas.width + x) * 4 + 3]
    }

    fn total(canvas: &Canvas) -> f64 {
        canvas.pixels.chunks(4).map(|pixel| f64::from(pixel[3]) / 255.0).sum()
    }

    #[test]
    fn a_box_on_whole_pixels_has_no_blurred_side() {
        let mut canvas = Canvas::new(20, 20);
        canvas.fill(Place::HERE, Round { x: 4.0, y: 5.0, w: 10.0, h: 8.0, r: 0.0 }, RED);
        assert_eq!(total(&canvas), 80.0);
        assert_eq!((alpha(&canvas, 4, 5), alpha(&canvas, 3, 5), alpha(&canvas, 13, 12)), (255, 0, 255));
    }

    #[test]
    fn shapes_cover_their_own_area() {
        let mut canvas = Canvas::new(60, 60);
        canvas.fill(Place::HERE, Round::circle(30.3, 29.6, 11.0), RED);
        assert!((total(&canvas) - std::f64::consts::PI * 121.0).abs() < 2.0, "{}", total(&canvas));
        canvas.clear();
        assert_eq!(total(&canvas), 0.0);
        canvas.strokes(Place::HERE, &[[[10.0, 30.0], [40.0, 30.0]]], 3.0, RED);
        assert!((total(&canvas) - 90.0 - std::f64::consts::PI * 2.25).abs() < 1.0, "{}", total(&canvas));
    }

    #[test]
    fn letters_cover_their_own_area_wherever_they_are() {
        let square = |x: f32, y: f32, w: f32| {
            let p = [[x, y], [x + w, y], [x + w, y + w], [x, y + w]];
            [[p[0], p[1]], [p[1], p[2]], [p[2], p[3]], [p[3], p[0]]]
        };
        for (x, y) in [(5.0, 5.0), (5.3, 4.8), (7.75, 9.5)] {
            let mut canvas = Canvas::new(30, 30);
            canvas.letters(Place::HERE, &square(x, y, 6.5), RED, |c| c);
            assert!((total(&canvas) - 42.25).abs() < 0.3, "{}", total(&canvas));
        }
        // Half of it is left of the canvas and above it.
        let mut canvas = Canvas::new(30, 30);
        canvas.letters(Place::HERE, &square(-4.0, -4.0, 8.0), RED, |c| c);
        assert_eq!((total(&canvas), alpha(&canvas, 3, 3), alpha(&canvas, 4, 3)), (16.0, 255, 0));
    }

    #[test]
    fn a_turned_shape_keeps_its_size_and_place() {
        let mut canvas = Canvas::new(60, 60);
        let place = Place::around(30.0, 30.0, 0.7, 0.5);
        canvas.fill(place, Round { x: 10.0, y: 20.0, w: 40.0, h: 20.0, r: 0.0 }, RED);
        assert!((total(&canvas) - 200.0).abs() < 2.0, "{}", total(&canvas));
        assert_eq!(alpha(&canvas, 30, 30), 255);
        let [x, y] = place.back().map(place.map([12.0, 34.0]));
        assert!((x - 12.0).abs() < 1e-9 && (y - 34.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_leaves_the_clip_or_the_canvas() {
        let mut canvas = Canvas::new(40, 40);
        canvas.clip(Place::HERE, Round { x: 10.0, y: 10.0, w: 10.0, h: 10.0, r: 0.0 });
        canvas.strokes(Place::HERE, &[[[-30.0, 15.0], [80.0, 15.0]]], 4.0, RED);
        assert_eq!(total(&canvas), 40.0);
        canvas.picture([-3, 12], 60, &[255; 60 * 4 * 5], 1.0);
        // Four of its five rows are already painted.
        assert_eq!(total(&canvas), 50.0);
    }

    #[test]
    fn fading_keeps_the_color() {
        let mut canvas = Canvas::new(4, 4);
        canvas.fill(Place::HERE, Round { x: 0.0, y: 0.0, w: 4.0, h: 4.0, r: 0.0 }, RED);
        canvas.fade(0.5);
        assert_eq!(canvas.pixels[..4], [0, 0, 128, 128]);
    }
}
