//! HdrHistogram view over the retained gateway CSV; raw rows remain authoritative.
use hdrhistogram::Histogram;
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err("usage: t9-hdr-summary RAW_CSV OUTPUT_JSON".into());
    }
    let content = fs::read_to_string(&args[0])?;
    let mut histogram = Histogram::<u64>::new_with_max(60_000_000_000, 3)?;
    let mut count = 0usize;
    for (line_number, line) in content.lines().enumerate() {
        if line_number == 0 {
            if line != "request_index,duration_ns" {
                return Err("invalid CSV header".into());
            }
            continue;
        }
        let (index, value) = line.split_once(',').ok_or("invalid CSV row")?;
        if index.parse::<usize>()? != count {
            return Err("missing or duplicate request index".into());
        }
        let ns: u64 = value.parse()?;
        if ns == 0 {
            return Err("zero latency cannot be represented in this histogram".into());
        }
        histogram.record(ns)?;
        count += 1;
    }
    if count == 0 {
        return Err("no samples".into());
    }
    let result = serde_json::json!({"raw_csv":args[0],"samples":count,
        "unit":"nanoseconds","significant_figures":3,
        "p50_ns":histogram.value_at_quantile(0.50),
        "p95_ns":histogram.value_at_quantile(0.95),
        "p99_ns":histogram.value_at_quantile(0.99),
        "p99_9_ns":histogram.value_at_quantile(0.999),
        "max_ns":histogram.max()});
    fs::write(&args[1], serde_json::to_vec_pretty(&result)?)?;
    Ok(())
}
