//! T9 diagnostic: same bounded-key RESP2 SET workload on io_uring and epoll.
//! Closed-loop, one outstanding request per connection; NOT an open-loop test.
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("T9 requires dedicated Linux");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
mod linux {
    use iouring_mcp_redis::resp::RespClient;
    use redis::AsyncCommands;
    use serde::Serialize;
    use sqring_bench::{summarize, LatencySummary};
    use std::{fs, time::Instant};

    #[derive(Serialize)]
    struct Arm {
        driver: &'static str,
        summary: LatencySummary,
        samples_ns: Vec<u64>,
    }
    #[derive(Serialize)]
    struct Artifact {
        schema_version: u32,
        condition: &'static str,
        connections: usize,
        warmup_per_connection: usize,
        measured_per_connection: usize,
        order: Vec<&'static str>,
        arms: Vec<Arm>,
    }
    fn inputs(i: usize) -> (String, String) {
        (format!("t9:{:04}", i % 1024), "x".repeat(128))
    }
    async fn io_arm(address: &str, n: usize, ops: usize) -> Result<Arm, String> {
        if monoio::utils::uring_capability() != monoio::utils::UringCapability::Available {
            return Err("forced io_uring unavailable; refusing fallback".into());
        }
        let mut clients = Vec::with_capacity(n);
        for c in 0..n {
            let mut client = RespClient::connect(address)
                .await
                .map_err(|e| e.to_string())?;
            for i in 0..100 {
                let (key, value) = inputs(c * ops + i);
                client.set(&key, &value).await.map_err(|e| e.to_string())?;
            }
            clients.push(client);
        }
        let started = Instant::now();
        let mut tasks = Vec::with_capacity(n);
        for (c, mut client) in clients.into_iter().enumerate() {
            tasks.push(monoio::spawn(async move {
                let mut samples = Vec::with_capacity(ops);
                for i in 0..ops {
                    let tick = Instant::now();
                    let (key, value) = inputs(c * ops + i);
                    client.set(&key, &value).await.map_err(|e| e.to_string())?;
                    samples.push(tick.elapsed().as_nanos() as u64);
                }
                Ok::<_, String>(samples)
            }));
        }
        let mut samples = Vec::with_capacity(n * ops);
        for task in tasks {
            samples.extend(task.await.map_err(|e| e.to_string())??);
        }
        let elapsed = started.elapsed().as_nanos() as u64;
        let summary = summarize(samples.clone(), elapsed).map_err(str::to_owned)?;
        Ok(Arm {
            driver: "monoio-forced-io_uring",
            summary,
            samples_ns: samples,
        })
    }
    fn epoll_arm(address: String, n: usize, ops: usize) -> Result<Arm, String> {
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            rt.block_on(async move {
                let client = redis::Client::open(format!("redis://{address}/"))
                    .map_err(|e| e.to_string())?;
                let mut connections = Vec::with_capacity(n);
                for c in 0..n {
                    let mut connection = client
                        .get_multiplexed_tokio_connection()
                        .await
                        .map_err(|e| e.to_string())?;
                    for i in 0..100 {
                        let (key, value) = inputs(c * ops + i);
                        let _: () = connection
                            .set(&key, &value)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    connections.push(connection);
                }
                let started = Instant::now();
                let mut tasks = Vec::with_capacity(n);
                for (c, mut connection) in connections.into_iter().enumerate() {
                    tasks.push(tokio::spawn(async move {
                        let mut samples = Vec::with_capacity(ops);
                        for i in 0..ops {
                            let tick = Instant::now();
                            let (key, value) = inputs(c * ops + i);
                            let _: () = connection
                                .set(&key, &value)
                                .await
                                .map_err(|e| e.to_string())?;
                            samples.push(tick.elapsed().as_nanos() as u64);
                        }
                        Ok::<_, String>(samples)
                    }));
                }
                let mut samples = Vec::with_capacity(n * ops);
                for task in tasks {
                    samples.extend(task.await.map_err(|e| e.to_string())??);
                }
                let elapsed = started.elapsed().as_nanos() as u64;
                let summary = summarize(samples.clone(), elapsed).map_err(str::to_owned)?;
                Ok(Arm {
                    driver: "redis-crate-Tokio-epoll",
                    summary,
                    samples_ns: samples,
                })
            })
        })
        .join()
        .map_err(|_| "Tokio worker panicked".to_owned())?
    }
    pub fn main() -> Result<(), String> {
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        if args.len() != 5 && args.len() != 6 {
            return Err("usage: t9-redis-sweep ADDRESS CONNECTIONS OPS_PER_CONNECTION ORDER(io-first|epoll-first) OUTPUT [io|epoll]".into());
        }
        let address = &args[0];
        let n: usize = args[1].parse().map_err(|_| "invalid CONNECTIONS")?;
        let ops: usize = args[2].parse().map_err(|_| "invalid OPS_PER_CONNECTION")?;
        if n == 0 || ops == 0 || n.checked_mul(ops).is_none() {
            return Err("invalid sample count".into());
        }
        let io_first = match args[3].as_str() {
            "io-first" => true,
            "epoll-first" => false,
            _ => return Err("invalid ORDER".into()),
        };
        let mut rt = monoio::RuntimeBuilder::<monoio::IoUringDriver>::new()
            .enable_timer()
            .build()
            .map_err(|e| e.to_string())?;
        let only = args.get(5).map(String::as_str);
        if !matches!(only, None | Some("io") | Some("epoll")) {
            return Err("invalid driver selector".into());
        }
        let mut arms = Vec::with_capacity(2);
        if only == Some("io") {
            arms.push(rt.block_on(io_arm(address, n, ops))?);
        } else if only == Some("epoll") {
            arms.push(epoll_arm(address.clone(), n, ops)?);
        } else if io_first {
            arms.push(rt.block_on(io_arm(address, n, ops))?);
            arms.push(epoll_arm(address.clone(), n, ops)?);
        } else {
            arms.push(epoll_arm(address.clone(), n, ops)?);
            arms.push(rt.block_on(io_arm(address, n, ops))?);
        }
        let artifact = Artifact {
            schema_version: 1,
            condition: "RESP2 SET; 128-byte value; bounded 1024-key set; closed-loop depth 1; input construction timed; 100 warmups/connection",
            connections: n, warmup_per_connection: 100, measured_per_connection: ops,
            order: arms.iter().map(|arm| arm.driver).collect(), arms,
        };
        let json = serde_json::to_vec(&artifact).map_err(|e| e.to_string())?;
        fs::write(&args[4], json).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = linux::main() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
