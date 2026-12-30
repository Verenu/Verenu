//! Predicts the next bit of a text from everything both devices have already seen on this
//! connection. Many small guesses, each from a different piece of context, are mixed by
//! weights that learn as they go. Integer arithmetic only: the two devices must reach
//! exactly the same prediction, whatever their processor.

use crate::wide;

/// Guesses per bit: one per context, taken two ways, plus the match model and a constant.
const CONTEXTS: usize = 12;
const INPUTS: usize = CONTEXTS * 2 + 3;
/// Room for the inputs in whole vector registers. The rest stays zero and changes nothing.
const WIDE: usize = INPUTS.next_multiple_of(4);
const TABLE_BITS: u32 = 20;
const HISTORY_BITS: u32 = 20;
const MATCH_BITS: u32 = 16;
const MIN_MATCH: usize = 5;
const SHORT_MATCH: usize = 3;

/// 4096 / (1 + e^(-d / 256)), interpolated between fixed points so that no
/// floating-point result can differ between platforms.
const fn squash_exact(d: i32) -> i32 {
    const POINTS: [i32; 33] = [
        1, 2, 3, 6, 10, 16, 27, 45, 73, 120, 194, 310, 488, 747, 1101, 1546, 2047, 2549, 2994, 3348,
        3607, 3785, 3901, 3975, 4024, 4050, 4068, 4079, 4085, 4089, 4092, 4093, 4094,
    ];
    if d > 2047 { return 4095; }
    if d < -2047 { return 1; }
    let weight = d & 127;
    let index = ((d >> 7) + 16) as usize;
    (POINTS[index] * (128 - weight) + POINTS[index + 1] * weight + 64) >> 7
}

static SQUASH: [i16; 4096] = {
    let mut table = [0; 4096];
    let mut index = 0;
    while index < 4096 { table[index] = squash_exact(index as i32 - 2048) as i16; index += 1; }
    table
};

/// The inverse of `SQUASH`.
static STRETCH: [i16; 4096] = {
    let mut table = [2047; 4096];
    let mut next = 0;
    let mut d = -2047;
    while d <= 2047 {
        while next <= squash_exact(d) as usize && next < 4096 { table[next] = d as i16; next += 1; }
        d += 1;
    }
    table
};

static RATE: [i32; 256] = {
    let mut table = [0; 256];
    let mut count = 0;
    while count < 256 { table[count] = 65536 * 2 / (count as i32 * 2 + 3); count += 1; }
    table
};

fn squash(d: i32) -> i32 { i32::from(SQUASH[(d.clamp(-2047, 2047) + 2048) as usize]) }
fn stretch(p: i32) -> i32 { i32::from(STRETCH[p.clamp(0, 4095) as usize]) }

fn mix_hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x2f0b_4c47).wrapping_add(b.wrapping_mul(0x9e37_79b1)).wrapping_add(0x3c6e_f372);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca77);
    h ^ (h >> 13)
}

/// A probability that starts by moving fast and settles as it is used.
#[derive(Clone, Copy)]
pub(crate) struct Chance { p: u16, seen: u8 }

impl Chance {
    pub(crate) const EVEN: Chance = Chance { p: 32768, seen: 0 };

    pub(crate) fn p12(self) -> i32 { (i32::from(self.p) >> 4).clamp(1, 4095) }

    pub(crate) fn update(&mut self, bit: bool, limit: u8) {
        // Without branches: which way they go is close to random, and a wrong guess of the
        // processor costs more than all the arithmetic here.
        let target = -i32::from(bit) & 65535;
        let p = i32::from(self.p);
        self.p = (p + (((target - p) as i64 * i64::from(RATE[self.seen as usize])) >> 16) as i32).clamp(16, 65519) as u16;
        self.seen += u8::from(self.seen < limit);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Slot { p: u16, seen: u8, check: u8 }

const EMPTY: Slot = Slot { p: 32768, seen: 0, check: 0 };

#[derive(Clone)]
struct Mixer<const N: usize> { weights: Vec<[i32; N]>, chosen: usize, output: i32 }

impl<const N: usize> Mixer<N> {
    fn new(sets: usize, weight: i32) -> Self { Self { weights: vec![[weight; N]; sets], chosen: 0, output: 2048 } }

    fn mix(&mut self, inputs: &[i32; N], set: usize) -> i32 {
        self.chosen = set;
        let stretched = (wide::dot(inputs, &self.weights[set]) >> 16).clamp(-2047, 2047) as i32;
        self.output = squash(stretched);
        stretched
    }

    fn update(&mut self, inputs: &[i32; N], bit: bool, rate: i32) {
        let error = ((i32::from(bit) << 12) - self.output) * rate;
        wide::learn(inputs, error, &mut self.weights[self.chosen]);
    }
}

/// Corrects a finished prediction from how often it was right in the same situation.
#[derive(Clone)]
struct Refine { cells: Vec<u16>, index: usize }

impl Refine {
    fn new(contexts: usize) -> Self {
        let row: Vec<u16> = (0..33).map(|j| (squash((j - 16) * 128) * 16) as u16).collect();
        Self { cells: (0..contexts).flat_map(|_| row.iter().copied()).collect(), index: 0 }
    }

    fn refine(&mut self, stretched: i32, context: usize) -> i32 {
        let position = stretched + 2048;
        let low = (position >> 7) as usize;
        let weight = position & 127;
        self.index = context * 33 + low + usize::from(weight >= 64);
        (i32::from(self.cells[context * 33 + low]) * (128 - weight) + i32::from(self.cells[context * 33 + low + 1]) * weight) >> 11
    }

    fn update(&mut self, bit: bool) {
        let cell = &mut self.cells[self.index];
        let target = if bit { 65535 } else { 0 };
        *cell = (i32::from(*cell) + ((target - i32::from(*cell)) >> 7)) as u16;
    }
}

/// What differs from the same table in another model, in the smaller of two forms.
#[derive(Clone)]
enum Changes<T> {
    Few(Vec<(u32, T)>),
    /// One bit for each cell says whether its value follows.
    Many(Vec<u64>, Vec<T>),
}

impl<T: Copy + PartialEq> Changes<T> {
    fn between(table: &[T], start: &[T]) -> Self {
        let changed = || table.iter().zip(start).enumerate().filter(|(_, (now, then))| now != then);
        let count = changed().count();
        if count * size_of::<(u32, T)>() <= table.len() / 8 + count * size_of::<T>() {
            let mut pairs = Vec::with_capacity(count);
            pairs.extend(changed().map(|(at, (now, _))| (at as u32, *now)));
            return Self::Few(pairs);
        }
        let mut marks = vec![0u64; table.len().div_ceil(64)];
        let mut values = Vec::with_capacity(count);
        for (at, (now, _)) in changed() {
            marks[at / 64] |= 1 << (at % 64);
            values.push(*now);
        }
        Self::Many(marks, values)
    }

    fn apply(&self, table: &mut [T]) {
        match self {
            Self::Few(pairs) => for (at, value) in pairs { table[*at as usize] = *value; },
            Self::Many(marks, values) => {
                let mut values = values.iter();
                for (index, mark) in marks.iter().enumerate() {
                    let mut left = *mark;
                    while left != 0 {
                        if let Some(value) = values.next() { table[index * 64 + left.trailing_zeros() as usize] = *value; }
                        left &= left - 1;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    fn bytes(&self) -> usize {
        match self {
            Self::Few(pairs) => pairs.capacity() * size_of::<(u32, T)>(),
            Self::Many(marks, values) => marks.len() * 8 + values.capacity() * size_of::<T>(),
        }
    }
}

/// The large tables of a model that is put away. The rest of it is small and stays as it is.
#[derive(Clone)]
pub(crate) struct Rest {
    slots: Changes<Slot>,
    history: Changes<u8>,
    matches: [Changes<u32>; 2],
    refine: [Changes<u16>; 2],
}

#[cfg(test)]
impl Rest {
    pub(crate) fn bytes(&self) -> usize {
        self.slots.bytes() + self.history.bytes() + self.matches.iter().map(Changes::bytes).sum::<usize>() + self.refine.iter().map(Changes::bytes).sum::<usize>()
    }
}

#[derive(Clone)]
pub struct Model {
    slots: Vec<Slot>,
    trust: Vec<Chance>,
    first: [Mixer<WIDE>; 3],
    last: Mixer<3>,
    refine: [Refine; 2],
    inputs: [i32; WIDE],
    middle: [i32; 3],
    hashes: [u32; CONTEXTS],
    /// Where the next bit's guesses are, and which text they must belong to.
    index: [usize; CONTEXTS],
    check: [u8; CONTEXTS],
    trust_index: [usize; CONTEXTS],
    partial: usize,
    prediction: i32,
    // Text history.
    history: Vec<u8>,
    position: usize,
    recent: u64,
    word: u32,
    previous_word: u32,
    older_word: u32,
    shape: u32,
    word_length: u32,
    kind: u32,
    // Repeats of earlier text.
    long_matches: Vec<u32>,
    short_matches: Vec<u32>,
    match_at: usize,
    match_length: usize,
    recovering: bool,
    match_trust: Vec<Chance>,
    match_index: usize,
    expected: Option<bool>,
}

impl Default for Model {
    fn default() -> Self { Self::new() }
}

impl Model {
    pub fn new() -> Self {
        // One row of 64 probabilities for each context and each number of sightings.
        let trust = (0..CONTEXTS * 1024).map(|cell| Chance { p: ((cell & 63) * 1024 + 512) as u16, seen: 6 }).collect();
        let mut model = Self {
            slots: vec![EMPTY; 1 << TABLE_BITS],
            trust,
            first: [Mixer::new(256, 1 << 14), Mixer::new(16 * 8, 1 << 14), Mixer::new((CONTEXTS + 1) * 8, 1 << 14)],
            last: Mixer::new(1, 65536 / 3),
            refine: [Refine::new(256), Refine::new(1 << 12)],
            inputs: [0; WIDE],
            middle: [0; 3],
            hashes: [0; CONTEXTS],
            index: [0; CONTEXTS],
            check: [0; CONTEXTS],
            trust_index: [0; CONTEXTS],
            partial: 1,
            prediction: 2048,
            history: vec![0; 1 << HISTORY_BITS],
            position: 0,
            recent: 0,
            word: 0,
            previous_word: 0,
            older_word: 0,
            shape: 0,
            word_length: 0,
            kind: 0,
            long_matches: vec![0; 1 << MATCH_BITS],
            short_matches: vec![0; 1 << MATCH_BITS],
            match_at: 0,
            match_length: 0,
            recovering: false,
            match_trust: vec![Chance { p: 49152, seen: 4 }; 64],
            match_index: 0,
            expected: None,
        };
        model.byte_done();
        model
    }

    /// Puts the large tables away. Until `wake`, the model cannot be used.
    pub(crate) fn rest(&mut self, start: &Self) -> Rest {
        let rest = Rest {
            slots: Changes::between(&self.slots, &start.slots),
            history: Changes::between(&self.history, &start.history),
            matches: [Changes::between(&self.long_matches, &start.long_matches), Changes::between(&self.short_matches, &start.short_matches)],
            refine: [0, 1].map(|index| Changes::between(&self.refine[index].cells, &start.refine[index].cells)),
        };
        (self.slots, self.history, self.long_matches, self.short_matches) = Default::default();
        for refine in &mut self.refine { refine.cells = Vec::new(); }
        rest
    }

    /// `start` has to be the same as for `rest`.
    pub(crate) fn wake(&mut self, rest: &Rest, start: Self) {
        (self.slots, self.history, self.long_matches, self.short_matches) = (start.slots, start.history, start.long_matches, start.short_matches);
        rest.slots.apply(&mut self.slots);
        rest.history.apply(&mut self.history);
        rest.matches[0].apply(&mut self.long_matches);
        rest.matches[1].apply(&mut self.short_matches);
        for ((mine, theirs), changes) in self.refine.iter_mut().zip(start.refine).zip(&rest.refine) {
            mine.cells = theirs.cells;
            changes.apply(&mut mine.cells);
        }
    }

    /// Tells the model what sort of text comes next.
    pub fn begin(&mut self, kind: u8) {
        self.kind = u32::from(kind) & 7;
        self.word = 0;
        self.word_length = 0;
        self.byte_done();
    }

    pub(crate) fn p(&self) -> i32 { self.prediction }

    /// Works out where the guesses for the next bit are. The table is bigger than most
    /// processor caches, so asking for all of them early saves most of the waiting.
    fn look_ahead(&mut self) {
        for context in 0..CONTEXTS {
            let hash = mix_hash(self.hashes[context], self.partial as u32);
            self.index[context] = (hash >> (32 - TABLE_BITS)) as usize;
            self.check[context] = (hash & 0xff) as u8;
            wide::prefetch(&self.slots[self.index[context]]);
        }
    }

    fn predict(&mut self) {
        let mut informed = 0;
        for context in 0..CONTEXTS {
            let slot = &mut self.slots[self.index[context]];
            let check = self.check[context];
            // Another text used this place, so start again.
            let same = -i32::from(slot.check == check);
            slot.p = ((i32::from(slot.p) - 32768 & same) + 32768) as u16;
            slot.seen &= same as u8;
            slot.check = check;
            let trust = context * 1024 + usize::from(slot.seen.min(15)) * 64 + usize::from(slot.p >> 10);
            self.trust_index[context] = trust;
            // Nothing seen yet means no guess.
            let known = slot.seen != 0;
            informed += usize::from(known);
            let mask = -i32::from(known);
            self.inputs[context * 2] = stretch(self.trust[trust].p12()) & mask;
            self.inputs[context * 2 + 1] = (i32::from(slot.p) - 32768) >> 7 & mask;
        }
        self.predict_match();
        self.inputs[INPUTS - 1] = 256;
        let match_level = match self.match_length { 0 => 0, 1..=4 => 1, 5..=7 => 2, 8..=11 => 3, 12..=19 => 4, 20..=31 => 5, 32..=63 => 6, _ => 7 };
        self.middle[0] = self.first[0].mix(&self.inputs, self.partial);
        self.middle[1] = self.first[1].mix(&self.inputs, match_level * 16 + self.kind as usize * 2 + usize::from(self.expected.is_some()));
        self.middle[2] = self.first[2].mix(&self.inputs, informed * 8 + (self.partial.ilog2() as usize & 7));
        let mixed = self.last.mix(&self.middle, 0);
        let base = squash(mixed);
        let one = self.refine[0].refine(mixed, self.partial);
        let two = self.refine[1].refine(mixed, (mix_hash(self.recent as u32 & 0xffff, self.partial as u32) >> 20) as usize);
        self.prediction = ((base + one + two * 2 + 2) >> 2).clamp(1, 4095);
    }

    fn predict_match(&mut self) {
        let slot = CONTEXTS * 2;
        self.expected = None;
        self.inputs[slot] = 0;
        self.inputs[slot + 1] = 0;
        if self.match_length == 0 { return; }
        let byte = usize::from(self.history[self.match_at & (self.history.len() - 1)]) | 256;
        let depth = self.partial.ilog2();
        if byte >> (8 - depth) != self.partial { self.lose_match(); return; }
        let expected = (byte >> (7 - depth)) & 1 == 1;
        self.expected = Some(expected);
        self.match_index = self.match_length.min(31) + if self.recovering { 32 } else { 0 };
        let confidence = stretch(self.match_trust[self.match_index].p12());
        self.inputs[slot] = if expected { confidence } else { -confidence };
        let length = (self.match_length.min(32) as i32) * 32;
        self.inputs[slot + 1] = if expected { length } else { -length };
    }

    /// Keeps the place in the earlier text: one changed character does not end the likeness.
    fn lose_match(&mut self) {
        self.recovering = self.match_length >= 8;
        self.match_length = 0;
    }

    pub(crate) fn update(&mut self, bit: bool) {
        let learned = self.index;
        self.partial = self.partial << 1 | usize::from(bit);
        let byte = self.partial;
        if byte < 256 { self.look_ahead(); }
        self.last.update(&self.middle, bit, 2);
        for mixer in &mut self.first { mixer.update(&self.inputs, bit, 6); }
        for refine in &mut self.refine { refine.update(bit); }
        for (slot, trust) in learned.into_iter().zip(self.trust_index) {
            let slot = &mut self.slots[slot];
            let trust = &mut self.trust[trust];
            let mut trusted = *trust;
            trusted.update(bit, 250);
            *trust = if slot.seen > 0 { trusted } else { *trust };
            let mut chance = Chance { p: slot.p, seen: slot.seen };
            chance.update(bit, 60);
            slot.p = chance.p;
            slot.seen = chance.seen;
        }
        if let Some(expected) = self.expected {
            self.match_trust[self.match_index].update(expected == bit, 250);
            if expected != bit { self.lose_match(); }
        }
        if byte < 256 { self.predict(); } else {
            self.partial = 1;
            self.push(byte as u8);
        }
    }

    fn push(&mut self, byte: u8) {
        let mask = self.history.len() - 1;
        self.history[self.position & mask] = byte;
        self.position += 1;
        self.recent = self.recent << 8 | u64::from(byte);
        let lower = byte.to_ascii_lowercase();
        let class = match byte {
            b'a'..=b'z' | 128.. => 1,
            b'A'..=b'Z' => 2,
            b'0'..=b'9' => 3,
            b' ' => 4,
            b'.' | b'!' | b'?' => 5,
            b',' | b';' | b':' => 6,
            _ => 7,
        };
        self.shape = self.shape << 3 | class;
        if lower.is_ascii_alphanumeric() || byte >= 128 || byte == b'\'' {
            self.word = mix_hash(self.word, u32::from(lower) + 1);
            self.word_length += 1;
        } else if self.word != 0 {
            self.older_word = self.previous_word;
            self.previous_word = self.word;
            self.word = 0;
            self.word_length = 0;
        }
        if self.match_length > 0 || self.recovering {
            self.match_at += 1;
            if self.match_length > 0 { self.match_length += 1; }
            if self.recovering && self.match_length > 16 { self.recovering = false; }
        }
        self.find_match(mask);
        self.byte_done();
    }

    /// How many of the last bytes also came before `candidate`, up to 32.
    #[inline(never)]
    fn shared_length(&self, candidate: usize, mask: usize) -> usize {
        (1..=candidate.min(32))
            .take_while(|back| self.history[(candidate - back) & mask] == self.history[(self.position - back) & mask])
            .count()
    }

    fn find_match(&mut self, mask: usize) {
        let long = (mix_hash((self.recent & 0xffff_ffff) as u32, (self.recent >> 32) as u32 & 0xff) >> (32 - MATCH_BITS)) as usize;
        let short = (mix_hash((self.recent & 0xff_ffff) as u32, 77) >> (32 - MATCH_BITS)) as usize;
        if self.match_length < MIN_MATCH {
            for (table, least, slot) in [(&self.long_matches, MIN_MATCH, long), (&self.short_matches, SHORT_MATCH, short)] {
                let candidate = table[slot] as usize;
                if candidate == 0 || self.position - candidate >= mask { continue; }
                let length = self.shared_length(candidate, mask);
                if length >= least && length > self.match_length {
                    self.match_at = candidate;
                    self.match_length = length;
                    self.recovering = false;
                    break;
                }
            }
            if self.match_length == 0 && self.recovering { self.match_length = 1; }
        }
        self.long_matches[long] = self.position as u32;
        self.short_matches[short] = self.position as u32;
    }

    fn byte_done(&mut self) {
        let recent = self.recent;
        let order = |bytes: u32| mix_hash((recent & ((1u64 << (8 * bytes.min(4))) - 1)) as u32, if bytes > 4 { (recent >> 32) as u32 & ((1u32 << (8 * (bytes - 4))) - 1) } else { 0 }).wrapping_add(bytes);
        self.hashes = [
            self.kind,
            mix_hash(recent as u32 & 0xff, self.kind + 16),
            order(2),
            order(3),
            order(4),
            order(5),
            order(6),
            mix_hash(self.word, 901),
            mix_hash(self.word, self.previous_word.wrapping_add(902)),
            mix_hash(mix_hash(self.word, self.previous_word), self.older_word.wrapping_add(903)),
            mix_hash(self.shape & 0x7fff, self.word_length.min(12) + 904),
            mix_hash(self.shape & 0x3f_ffff, recent as u32 & 0xff).wrapping_add(905),
        ];
        for (context, hash) in self.hashes.iter_mut().enumerate() { *hash = mix_hash(*hash, context as u32 * 0x101 + 7); }
        self.look_ahead();
        self.predict();
    }
}
