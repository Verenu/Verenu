use serde_json::{json, Value};

use super::protocol::SyncOp;
use super::wire::Wire;

const A: &str = "11111111-1111-4111-8111-111111111111";
const B: &str = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";

fn round_trip(writer: &mut Wire, reader: &mut Wire, op: &SyncOp, base: Option<&Value>) -> usize {
    writer.start_writing();
    writer.op(Some(op), base).unwrap();
    let bytes = writer.finish();
    let size = bytes.len();
    reader.start_reading(bytes);
    let (mut read, patch) = reader.op(None, None).unwrap();
    if let Some(patch) = patch { read.payload = patch.apply(base.unwrap().as_object().unwrap()); }
    assert_eq!(serde_json::to_value(&read).unwrap(), serde_json::to_value(op).unwrap());
    size
}

fn op(table: &str, row: &str, payload: Option<Value>) -> SyncOp {
    SyncOp { table: table.into(), row_uuid: row.into(), op: if payload.is_some() { "upsert" } else { "delete" }.into(), ts_ms: 1_766_966_000_123, origin: A.into(), origin_seq: 812, payload }
}

#[test]
fn unusual_payloads_survive_exactly() {
    let (mut writer, mut reader) = (Wire::new(A, B), Wire::new(A, B));
    let samples = [
        op("transcriptions", "not-a-uuid", Some(json!({"raw_text":"zero \u{0} byte","clean_text":"","words":-3,"created_at":"2026-02-30 25:00:00","odd":{"deep":[1,2.5,null,{"x":18446744073709551615u64}]}}))),
        op("transcriptions", "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA", Some(json!({"raw_text":"Grüße 👋 naïve","clean_text":"Grüße 👋 naïve","created_at":"0001-01-01 00:00:00","activity_day":"9999-12-31"}))),
        op("a_table_from_the_future", "x", Some(json!({"field":"value","list":[]}))),
        op("contexts", A, None),
        op("snippets", B, Some(json!("a bare string"))),
        op("vocabulary_review_payloads", "[\"dictionary\",\"a\",\"b\",3]", Some(json!({"payload":"{\"term\":\"x\"}","ts_ms":i64::MIN,"dictionary_uuid":""}))),
        SyncOp { ts_ms: i64::MAX, origin: "".into(), origin_seq: i64::MIN, ..op("dictionary", "", Some(json!({}))) },
    ];
    for sample in samples.iter().chain(&samples) { round_trip(&mut writer, &mut reader, sample, None); }
}

#[test]
fn patches_carry_only_what_changed() {
    let (mut writer, mut reader) = (Wire::new(A, B), Wire::new(A, B));
    let words: Vec<String> = (0..300).map(|index| format!("{index:08x}-aaaa-4aaa-8aaa-aaaaaaaaaaaa")).collect();
    let entries: Vec<Value> = words.iter().map(|uuid| json!({"uuid":uuid,"term":uuid[..8]})).collect();
    let old = json!({"name":"Work","custom_instructions":"Keep the tone friendly and never use bullet points in a reply.","dictionary_uuids":words,"dictionary_entries":entries,"updated_at":"2026-12-28 20:00:00","gone":1});
    let mut new = old.clone();
    new["name"] = json!("Work and home");
    new["custom_instructions"] = json!("Keep the tone formal and never use bullet points in a reply.");
    new["dictionary_uuids"].as_array_mut().unwrap().remove(120);
    new["dictionary_entries"].as_array_mut().unwrap().remove(120);
    new.as_object_mut().unwrap().remove("gone");
    new["added"] = json!(true);
    let size = round_trip(&mut writer, &mut reader, &op("contexts", B, Some(new)), Some(&old));
    assert!(size < 90, "a small edit to a Context with 300 words took {size} bytes");
}

#[test]
fn damaged_bytes_end_in_an_error_and_not_a_panic() {
    let sample = op("transcriptions", B, Some(json!({"raw_text":"Some words that were dictated","clean_text":"Some words that were dictated.","words":5})));
    let mut writer = Wire::new(A, B);
    writer.start_writing();
    writer.op(Some(&sample), None).unwrap();
    let bytes = writer.finish();
    for index in 0..bytes.len() * 8 {
        let mut damaged = bytes.clone();
        damaged[index / 8] ^= 1 << (index % 8);
        let mut reader = Wire::new(A, B);
        reader.start_reading(damaged);
        let _ = reader.op(None, None);
    }
}

#[test]
fn every_real_row_is_exact_and_small() {
    let (mut writer, mut reader) = (Wire::new(A, B), Wire::new(A, B));
    let mut history = 0;
    for op in &super::compat::tests::real_rows() {
        let size = round_trip(&mut writer, &mut reader, op, None);
        if matches!(op.table.as_str(), "transcriptions" | "api_calls") { history += size; }
        eprintln!("{:32} {size:4} bytes, {:5} as JSON", op.table, serde_json::to_vec(op).unwrap().len());
    }
    eprintln!("history {history}");
}

/// Only one side may be at rest, so it must not change a single byte.
#[test]
fn a_compressor_that_rested_goes_on_as_if_it_had_not() {
    let (mut steady, mut writer, mut reader) = (Wire::new(A, B), Wire::new(A, B), Wire::new(A, B));
    let write = |wire: &mut Wire, op: &SyncOp| {
        wire.start_writing();
        wire.op(Some(op), None).unwrap();
        wire.finish()
    };
    for index in 0..8 {
        let text = format!("Dictation {index} says that the {} is better than the last one, number {}.", ["red bike", "old map", "blue door"][index % 3], index * 7919);
        let sample = op("transcriptions", &format!("{index:08x}-aaaa-4aaa-8aaa-aaaaaaaaaaaa"), Some(json!({"raw_text":text,"clean_text":text,"words":14})));
        let bytes = write(&mut steady, &sample);
        assert_eq!(write(&mut writer, &sample), bytes);
        reader.start_reading(bytes);
        assert_eq!(serde_json::to_value(reader.op(None, None).unwrap().0).unwrap(), serde_json::to_value(&sample).unwrap());
        if index % 3 != 1 { writer.rest(); }
        if index % 3 != 2 { reader.rest(); }
        if index == 4 { for wire in [&mut writer, &mut reader] { wire.practice(std::slice::from_ref(&sample)); } steady.practice(std::slice::from_ref(&sample)); }
    }
}
