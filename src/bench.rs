use crate::resp::RespClient;
use hdrhistogram::Histogram;
use serde_json::json;
use std::time::{Duration, Instant};

pub async fn run_benchmark(iterations: usize) -> Result<serde_json::Value, String> {
    let redis_addr = "127.0.0.1:6379";

    // 1. Run io_uring (monoio) benchmark
    let mut monoio_client = match RespClient::connect(redis_addr).await {
        Ok(client) => client,
        Err(e) => return Err(format!("Failed to connect to Redis with monoio: {}", e)),
    };

    let mut hist_iouring = Histogram::<u64>::new(3).unwrap();
    let start_iouring = Instant::now();

    for i in 0..iterations {
        let key = format!("bench_key_{}", i);
        let val = format!("bench_val_{}", i);

        let op_start = Instant::now();
        if let Err(e) = monoio_client.set(&key, &val).await {
            return Err(format!("monoio SET failed: {}", e));
        }
        let elapsed_us = op_start.elapsed().as_micros() as u64;
        let _ = hist_iouring.record(elapsed_us.max(1));
    }

    let total_time_iouring = start_iouring.elapsed();

    // 2. Run epoll (tokio baseline) benchmark
    let mut hist_epoll = Histogram::<u64>::new(3).unwrap();

    let tokio_res = tokio::runtime::Runtime::new().unwrap().block_on(async {
        let client = redis::Client::open(format!("redis://{}", redis_addr))?;
        let mut con = client.get_tokio_connection().await?;

        let start_epoll = Instant::now();
        for i in 0..iterations {
            let key = format!("bench_key_{}", i);
            let val = format!("bench_val_{}", i);

            let op_start = Instant::now();
            let _: () = redis::cmd("SET")
                .arg(&key)
                .arg(&val)
                .query_async(&mut con)
                .await?;
            let elapsed_us = op_start.elapsed().as_micros() as u64;
            let _ = hist_epoll.record(elapsed_us.max(1));
        }
        Ok::<Duration, redis::RedisError>(start_epoll.elapsed())
    });

    let total_time_epoll: Duration = match tokio_res {
        Ok(duration) => duration,
        Err(e) => return Err(format!("tokio baseline SET failed: {}", e)),
    };

    // 3. Compute metric comparison
    let iouring_ms = total_time_iouring.as_millis();
    let epoll_ms = total_time_epoll.as_millis();

    let iouring_ops_sec = (iterations as f64) / total_time_iouring.as_secs_f64();
    let epoll_ops_sec = (iterations as f64) / total_time_epoll.as_secs_f64();

    let speedup = epoll_ms as f64 / iouring_ms.max(1) as f64;

    Ok(json!({
        "iterations": iterations,
        "io_uring": {
            "total_time_ms": iouring_ms,
            "avg_per_op_us": (iouring_ms as f64 * 1000.0) / iterations as f64,
            "ops_per_sec": iouring_ops_sec as u64,
            "p50_us": hist_iouring.value_at_quantile(0.50),
            "p95_us": hist_iouring.value_at_quantile(0.95),
            "p99_us": hist_iouring.value_at_quantile(0.99),
        },
        "epoll": {
            "total_time_ms": epoll_ms,
            "avg_per_op_us": (epoll_ms as f64 * 1000.0) / iterations as f64,
            "ops_per_sec": epoll_ops_sec as u64,
            "p50_us": hist_epoll.value_at_quantile(0.50),
            "p95_us": hist_epoll.value_at_quantile(0.95),
            "p99_us": hist_epoll.value_at_quantile(0.99),
        },
        "speedup_multiplier": format!("{:.2}x", speedup)
    }))
}
