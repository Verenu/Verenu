//! measure <prime-file|-> <samples: raw TAB clean per line>
use std::time::Instant;
use verenu_sync_codec::Coder;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let samples = std::fs::read_to_string(&args[2]).unwrap();
    let samples: Vec<(&str, &str)> = samples.lines().filter_map(|line| line.split_once('\t')).collect();
    let mut base = Coder::new();
    if args[1] != "-" {
        let prime = std::fs::read(&args[1]).unwrap();
        let started = Instant::now();
        for part in prime.split(|b| *b == b'\n') { base.text(0, part, usize::MAX); }
        base.start_writing();
        eprintln!("primed {} bytes in {:?}", prime.len(), started.elapsed());
    }
    let (mut alone, mut raw_only) = (0, 0);
    for (raw, clean) in samples.iter().take(100) {
        let mut coder = base.clone();
        coder.text(0, raw.as_bytes(), usize::MAX);
        coder.text(1, clean.as_bytes(), usize::MAX);
        alone += coder.finish().len();
        let mut coder = base.clone();
        coder.text(0, raw.as_bytes(), usize::MAX);
        raw_only += coder.finish().len();
    }
    let count = samples.len().min(100);
    let started = Instant::now();
    let (mut writer, mut reader) = (base.clone(), base.clone());
    let (mut total, mut plain) = (0, 0);
    for (raw, clean) in &samples {
        writer.start_writing();
        writer.text(0, raw.as_bytes(), usize::MAX);
        writer.text(1, clean.as_bytes(), usize::MAX);
        let bytes = writer.finish();
        total += bytes.len();
        plain += raw.len() + clean.len();
        reader.start_reading(bytes);
        assert_eq!(reader.text(0, b"", usize::MAX).unwrap(), raw.as_bytes());
        assert_eq!(reader.text(1, b"", usize::MAX).unwrap(), clean.as_bytes());
    }
    println!("each alone {:.1} B ({:.1} raw), in a row {:.1} B, plain {:.1} B, {} pairs, both ways {:.2} MB/s", alone as f64 / count as f64, raw_only as f64 / count as f64,
        total as f64 / samples.len() as f64, plain as f64 / samples.len() as f64, samples.len(), 2.0 * plain as f64 / 1e6 / started.elapsed().as_secs_f64());
}
