//! Timing of the steps every conversion runs: reading Simai and RPE, converting between the two playfields, writing
//! both formats back and storing URC JSON. The charts are generated, so the numbers compare commits on one machine;
//! they say nothing about real charts or target devices.
//!
//! Run with `cargo bench -p urg-tests --bench pipeline`; add `-- simai` to run only the benchmarks whose name has
//! `simai` in it.

#![allow(missing_docs)]

use std::fmt::Write as _;
use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use urg_converter::{Strategy, Target, convert};
use urg_format_rpe::Rpe;
use urg_format_simai::Simai;
use urg_urc::{ChartFormat, Document, ExportOptions};

/// Chart sizes in measures of sixteenth notes. 200 measures is about a long song at 180 BPM with every slot filled.
const MEASURES: [usize; 2] = [20, 200];

/// The notes one measure cycles through: taps, a double, a hold, slides of several shapes, a break, Touch and EX.
const PATTERN: [&str; 16] = [
    "1", "2", "3/7", "4h[8:1]", "5", "6-2[8:1]", "7", "8b", "B1", "C", "1>5[8:1]", "2x", "3", "4^7[8:1]", "E2", "5",
];

/// A Simai chart with `measures` measures of sixteenth notes, a BPM change every eight measures.
fn simai_chart(measures: usize) -> String {
    let mut text = String::from("&title=Benchmark\n&inote_5=(180){16}");
    for measure in 0..measures {
        if measure % 8 == 7 {
            let bpm = if measure % 16 == 7 { 200 } else { 180 };
            let _ = write!(text, "({bpm})");
        }
        for note in PATTERN {
            text.push_str(note);
            text.push(',');
        }
        text.push('\n');
    }
    text.push_str("E\n");
    text
}

fn simai_document(measures: usize) -> Document {
    Simai
        .import(simai_chart(measures).as_bytes())
        .unwrap_or_else(|error| panic!("the generated Simai chart does not read: {error}"))
        .document
}

fn lines_document(measures: usize) -> Document {
    convert(&simai_document(measures), Target::Lines, Strategy::BestEffort)
        .unwrap_or_else(|error| panic!("the generated chart does not convert: {error}"))
        .0
}

fn rpe_chart(measures: usize) -> Vec<u8> {
    Rpe.export(&lines_document(measures), &ExportOptions::default())
        .unwrap_or_else(|error| panic!("the converted chart does not write as RPE: {error}"))
        .bytes
}

fn read(c: &mut Criterion) {
    let mut group = c.benchmark_group("read");
    for measures in MEASURES {
        let simai = simai_chart(measures);
        group.throughput(Throughput::Bytes(simai.len() as u64));
        group.bench_with_input(BenchmarkId::new("simai", measures), simai.as_bytes(), |b, input| {
            b.iter(|| Simai.import(black_box(input)));
        });
        let rpe = rpe_chart(measures);
        group.throughput(Throughput::Bytes(rpe.len() as u64));
        group.bench_with_input(BenchmarkId::new("rpe", measures), rpe.as_slice(), |b, input| {
            b.iter(|| Rpe.import(black_box(input)));
        });
    }
    group.finish();
}

fn conversion(c: &mut Criterion) {
    let mut group = c.benchmark_group("convert");
    for measures in MEASURES {
        let ring = simai_document(measures);
        group.bench_with_input(BenchmarkId::new("ring_to_lines", measures), &ring, |b, document| {
            b.iter(|| convert(black_box(document), Target::Lines, Strategy::BestEffort));
        });
        // Read back from RPE, so the conversion cannot restore the ring playfield kept from the Simai chart.
        let lines = Rpe
            .import(&rpe_chart(measures))
            .unwrap_or_else(|error| panic!("the written RPE chart does not read back: {error}"))
            .document;
        group.bench_with_input(BenchmarkId::new("lines_to_ring", measures), &lines, |b, document| {
            b.iter(|| convert(black_box(document), Target::Ring, Strategy::BestEffort));
        });
    }
    group.finish();
}

fn write(c: &mut Criterion) {
    let mut group = c.benchmark_group("write");
    for measures in MEASURES {
        let ring = simai_document(measures);
        group.bench_with_input(BenchmarkId::new("simai", measures), &ring, |b, document| {
            b.iter(|| Simai.export(black_box(document), &ExportOptions::default()));
        });
        let lines = lines_document(measures);
        group.bench_with_input(BenchmarkId::new("rpe", measures), &lines, |b, document| {
            b.iter(|| Rpe.export(black_box(document), &ExportOptions::default()));
        });
    }
    group.finish();
}

fn urc(c: &mut Criterion) {
    let mut group = c.benchmark_group("urc");
    for measures in MEASURES {
        let document = lines_document(measures);
        let json = urg_urc::package::document_to_json(&document)
            .unwrap_or_else(|error| panic!("the document does not serialize: {error}"));
        group.bench_with_input(BenchmarkId::new("to_json", measures), &document, |b, document| {
            b.iter(|| urg_urc::package::document_to_json(black_box(document)));
        });
        group.throughput(Throughput::Bytes(json.len() as u64));
        group.bench_with_input(BenchmarkId::new("parse", measures), json.as_slice(), |b, input| {
            b.iter(|| urg_urc::package::parse_document(black_box(input)));
        });
        group.bench_with_input(BenchmarkId::new("validate", measures), &document, |b, document| {
            b.iter(|| urg_urc::validate(black_box(document)));
        });
    }
    group.finish();
}

criterion_group!(benches, read, conversion, write, urc);
criterion_main!(benches);
