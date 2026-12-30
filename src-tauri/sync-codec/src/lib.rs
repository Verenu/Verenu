//! Bits in, bits out. [`Coder`] writes and reads through the same calls, so one function
//! describes both directions of a format and the two cannot drift apart.

mod model;
mod wide;

pub use model::Model;
use model::Chance;

const SMALL: usize = 1 << 14;
/// Changes that [`Coder::forget`] can undo.
const TRAIL: usize = 1024;

/// Turns predictions into bytes. Well-predicted bits cost almost nothing.
enum Tape { Write(Vec<u8>), Read { bytes: Vec<u8>, at: usize, code: u32 }, Practice }

/// A message put aside by [`Coder::practice`].
pub struct Paused(Tape);

/// One direction of one connection. The model remembers across messages.
pub struct Coder {
    model: Model,
    small: Vec<Chance>,
    /// What this message changed in `small`, oldest first, while it is short.
    trail: Vec<(u16, Chance)>,
    tape: Tape,
    low: u32,
    high: u32,
    rest: Option<model::Rest>,
}

impl Clone for Coder {
    fn clone(&self) -> Self {
        Self { model: self.model.clone(), small: self.small.clone(), trail: Vec::new(), tape: Tape::Write(Vec::new()), low: 0, high: u32::MAX, rest: self.rest.clone() }
    }
}

impl Default for Coder {
    fn default() -> Self { Self::new() }
}

impl Coder {
    pub fn new() -> Self {
        Self { model: Model::new(), small: vec![Chance::EVEN; SMALL], trail: Vec::new(), tape: Tape::Write(Vec::new()), low: 0, high: u32::MAX, rest: None }
    }

    /// Between messages, gives back most of the memory: only what this model has learned since
    /// `start` stays. It has to [`wake`](Self::wake) with an equal `start` before the next one.
    pub fn rest(&mut self, start: &Self) {
        if self.rest.is_none() { self.rest = Some(self.model.rest(&start.model)); }
    }

    pub fn resting(&self) -> bool { self.rest.is_some() }

    pub fn wake(&mut self, start: Self) {
        if let Some(rest) = self.rest.take() { self.model.wake(&rest, start.model); }
    }

    pub fn start_writing(&mut self) {
        self.trail.clear();
        self.tape = Tape::Write(Vec::new());
        self.low = 0;
        self.high = u32::MAX;
    }

    pub fn start_reading(&mut self, bytes: Vec<u8>) {
        let code = (0..4).fold(0, |code, index| code << 8 | u32::from(bytes.get(index).copied().unwrap_or(0)));
        self.trail.clear();
        self.tape = Tape::Read { bytes, at: 4, code };
        self.low = 0;
        self.high = u32::MAX;
    }

    /// Everything written from here to [`Coder::resume`] trains the model and goes nowhere.
    pub fn practice(&mut self) -> Paused { Paused(std::mem::replace(&mut self.tape, Tape::Practice)) }

    /// Continues the message that was being written or read.
    pub fn resume(&mut self, paused: Paused) { self.tape = paused.0; }

    /// Undoes everything this message taught, so later ones cost what they would have cost
    /// without it. Works for short messages of flags, numbers, and plain bits, not for text.
    /// Returns false if the message was too long.
    #[must_use]
    pub fn forget(&mut self) -> bool {
        if self.trail.len() >= TRAIL { return false; }
        while let Some((index, chance)) = self.trail.pop() { self.small[usize::from(index)] = chance; }
        true
    }

    pub fn reading(&self) -> bool { matches!(self.tape, Tape::Read { .. }) }

    /// True once a reader has used far more than it was given, which only damage can cause.
    pub fn overrun(&self) -> bool { matches!(&self.tape, Tape::Read { bytes, at, .. } if *at > bytes.len() + 8) }

    /// Bits written so far in this message, for measurements.
    pub fn written(&self) -> f64 {
        let Tape::Write(bytes) = &self.tape else { return 0.0 };
        bytes.len() as f64 * 8.0 + 32.0 - (f64::from(self.high - self.low) + 1.0).log2()
    }

    /// Ends a message with the fewest bytes that still decode. Readers see zeros past the end.
    pub fn finish(&mut self) -> Vec<u8> {
        let Tape::Write(bytes) = &mut self.tape else { return Vec::new() };
        for keep in 0..=4u32 {
            let value = if keep == 0 { 0 } else { self.high >> (32 - 8 * keep) << (32 - 8 * keep) };
            if value >= self.low {
                bytes.extend_from_slice(&value.to_be_bytes()[..keep as usize]);
                break;
            }
        }
        while bytes.last() == Some(&0) { bytes.pop(); }
        std::mem::take(bytes)
    }

    fn step(&mut self, p12: i32, bit: bool) -> bool {
        if matches!(self.tape, Tape::Practice) { return bit; }
        let range = self.high - self.low;
        let middle = self.low + (range >> 12) * p12 as u32 + (((range & 0xfff) * p12 as u32) >> 12);
        let bit = match &self.tape { Tape::Read { code, .. } => *code <= middle, _ => bit };
        if bit { self.high = middle } else { self.low = middle + 1 }
        while (self.low ^ self.high) & 0xff00_0000 == 0 {
            match &mut self.tape {
                Tape::Write(bytes) => bytes.push((self.high >> 24) as u8),
                Tape::Read { bytes, at, code } => { *code = *code << 8 | u32::from(bytes.get(*at).copied().unwrap_or(0)); *at += 1; }
                Tape::Practice => {}
            }
            self.low <<= 8;
            self.high = self.high << 8 | 255;
        }
        bit
    }

    /// A yes or no that is usually the same in the same `place`.
    pub fn flag(&mut self, place: u32, value: bool) -> bool {
        let index = (place.wrapping_mul(0x9e37_79b1) >> 18) as usize & (SMALL - 1);
        if self.trail.len() < TRAIL { self.trail.push((index as u16, self.small[index])); }
        let bit = self.step(self.small[index].p12(), value);
        self.small[index].update(bit, 40);
        bit
    }

    /// Bits with no pattern to find, such as the random part of an identifier.
    pub fn plain(&mut self, value: u64, bits: u32) -> u64 {
        (0..bits).rev().fold(0, |sofar, shift| sofar << 1 | u64::from(self.step(2048, value >> shift & 1 == 1)))
    }

    /// A number. Its size is learned per `place`, then its leading bits.
    pub fn number(&mut self, place: u32, value: u64) -> u64 {
        let size = 64 - value.leading_zeros();
        let mut node = 1u32;
        for shift in (0..7).rev() {
            let bit = self.flag(place.wrapping_mul(131).wrapping_add(node), size >> shift & 1 == 1);
            node = node << 1 | u32::from(bit);
        }
        let size = (node & 127).min(64);
        if size <= 1 { return u64::from(size); }
        let mut result = 1u64;
        for shift in (0..size - 1).rev() {
            let bit = value >> shift & 1 == 1;
            let read = if size - 1 - shift <= 3 {
                let lead = (result as u32) | size << 8;
                self.flag(place.wrapping_mul(131).wrapping_add(0x5_0000 + lead), bit)
            } else {
                self.step(2048, bit)
            };
            result = result << 1 | u64::from(read);
        }
        result
    }

    pub fn signed(&mut self, place: u32, value: i64) -> i64 {
        let folded = self.number(place, (value << 1 ^ value >> 63) as u64);
        (folded >> 1) as i64 ^ -((folded & 1) as i64)
    }

    /// Text without zero bytes. A zero marks its end, which the model learns to expect.
    /// Returns `None` if damaged input decodes to more than `limit` bytes.
    pub fn text(&mut self, kind: u8, value: &[u8], limit: usize) -> Option<Vec<u8>> {
        self.model.begin(kind);
        let mut result = Vec::with_capacity(value.len());
        let mut source = value.iter().copied();
        loop {
            let byte = source.next().unwrap_or(0);
            let mut read = 0u8;
            for shift in (0..8).rev() {
                let bit = self.step(self.model.p(), byte >> shift & 1 == 1);
                self.model.update(bit);
                read = read << 1 | u8::from(bit);
            }
            if read == 0 { return Some(result); }
            result.push(read);
            if result.len() > limit || self.overrun() { return None; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_model_is_small_and_wakes_up_the_same() {
        let start = || { let mut coder = Coder::new(); coder.text(0, include_bytes!("prime.txt"), usize::MAX); coder };
        let size = |coder: &Coder| coder.rest.as_ref().map_or(0, model::Rest::bytes);
        let mut packed = start();
        packed.rest(&Coder::new());
        assert!(size(&packed) < 1_900_000, "{} bytes", size(&packed));
        // Packed and opened again, it is still the same start.
        let start = || { let mut coder = packed.clone(); coder.wake(Coder::new()); coder };
        let (mut steady, mut rested) = (start(), start());
        for text in ["A first message about the weather in the mountains.", "A second one, which is about lunch."] {
            rested.rest(&start());
            assert!(size(&rested) < 200_000, "{} bytes", size(&rested));
            rested.wake(start());
            let [one, other] = [&mut steady, &mut rested].map(|coder| {
                coder.start_writing();
                coder.text(0, text.as_bytes(), usize::MAX);
                coder.finish()
            });
            assert_eq!(one, other);
        }
    }
}
