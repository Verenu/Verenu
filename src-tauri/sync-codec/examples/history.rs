//! history <prime-file> <samples>: what one dictation costs after the devices share more and more of them.
use std::time::Instant;
use verenu_sync_codec::Coder;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let samples = std::fs::read_to_string(&args[2]).unwrap();
    let samples: Vec<(&str, &str)> = samples.lines().filter_map(|line| line.split_once('\t')).collect();
    let mut base = Coder::new();
    for part in std::fs::read(&args[1]).unwrap().split(|b| *b == b'\n') { base.text(0, part, usize::MAX); }
    base.start_writing();
    let test = &samples[samples.len() - 100..];
    for shared in [0usize, 10, 50, 100, 200, 500, 1000, 2000] {
        if shared + 100 > samples.len() { break; }
        let mut coder = base.clone();
        let started = Instant::now();
        for (raw, clean) in &samples[samples.len() - 100 - shared..samples.len() - 100] {
            coder.start_writing();
            coder.text(0, raw.as_bytes(), usize::MAX);
            coder.text(1, clean.as_bytes(), usize::MAX);
        }
        let took = started.elapsed();
        let mut sizes: Vec<usize> = test.iter().map(|(raw, clean)| {
            let mut one = coder.clone();
            one.start_writing();
            one.text(0, raw.as_bytes(), usize::MAX);
            one.text(1, clean.as_bytes(), usize::MAX);
            one.finish().len()
        }).collect();
        sizes.sort();
        println!("{shared:5} shared: mean {:.1} B, median {} B, learned in {took:?}", sizes.iter().sum::<usize>() as f64 / 100.0, sizes[50]);
    }
}
