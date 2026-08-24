#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("goal9-advanced-bench requires Linux io_uring");
    std::process::exit(2);
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use io_uring::{cqueue, opcode, register::Restriction, types, IoUring};
    use serde::Serialize;
    use std::{
        fs::{self, OpenOptions},
        io::{self, Read},
        net::{TcpListener, TcpStream},
        os::fd::AsRawFd,
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };

    const SQPOLL_BATCHES: usize = 6;
    const SQPOLL_OPS_PER_BATCH: usize = 2_000;
    const SQPOLL_WARMUP_OPS: usize = 200;
    const NETWORK_BATCHES: usize = 10;
    const WAL_SENDS_PER_BATCH: usize = 500;
    const SNAPSHOT_SENDS_PER_BATCH: usize = 10;
    const CQE_F_NOTIF: u32 = 1 << 3;
    const NOTIF_USAGE_ZC_COPIED: u32 = 1 << 31;
    const REGISTER_BUFFERS: u8 = 0;
    const UNREGISTER_BUFFERS: u8 = 1;
    const REGISTER_ENABLE_RINGS: u8 = 12;

    #[derive(Debug, Serialize)]
    struct LatencyStats {
        operations: usize,
        mean_us: f64,
        p50_us: f64,
        p95_us: f64,
        p99_us: f64,
        throughput_ops_s: f64,
        cpu_ms: f64,
    }

    #[derive(Debug, Serialize)]
    struct SqpollResult {
        status: &'static str,
        reason: Option<String>,
        polling_cpu: Option<usize>,
        baseline_polling_cpu_utilization_percent: Option<f64>,
        sqpoll_cpu_utilization_percent: Option<f64>,
        baseline: Option<LatencyStats>,
        sqpoll: Option<LatencyStats>,
        latency_change_percent: Option<f64>,
        throughput_change_percent: Option<f64>,
        throughput_per_reserved_cpu_change_percent: Option<f64>,
    }

    #[derive(Debug, Serialize)]
    struct SendRow {
        payload: &'static str,
        payload_bytes: usize,
        ordinary: LatencyStats,
        send_zc: LatencyStats,
        latency_change_percent: f64,
        throughput_change_percent: f64,
        zero_copy_notifications: usize,
        copied_fallback_notifications: usize,
    }

    #[derive(Debug, Serialize)]
    struct ZeroCopyResult {
        status: &'static str,
        reason: Option<String>,
        rows: Vec<SendRow>,
    }

    #[derive(Debug, Serialize)]
    struct Report {
        schema_version: u32,
        kernel: String,
        logical_cpus: usize,
        registered_buffers: bool,
        sqpoll: SqpollResult,
        zero_copy_send: ZeroCopyResult,
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let output = std::env::args().nth(1).map(PathBuf::from);
        let kernel = kernel_release()?;
        let logical_cpus = std::thread::available_parallelism()?.get();
        let sqpoll = measure_sqpoll(logical_cpus);
        let (wal_payload, snapshot_payload) = sqring_persist::goal9_benchmark_payloads()?;
        let zero_copy_send = measure_zero_copy(&wal_payload, &snapshot_payload);
        let report = Report {
            schema_version: 1,
            kernel,
            logical_cpus,
            registered_buffers: true,
            sqpoll,
            zero_copy_send,
        };
        let encoded = serde_json::to_vec_pretty(&report)?;
        if let Some(path) = output {
            fs::write(path, &encoded)?;
        }
        println!("{}", String::from_utf8(encoded)?);
        Ok(())
    }

    fn measure_sqpoll(logical_cpus: usize) -> SqpollResult {
        if logical_cpus < 2 {
            return inconclusive_sqpoll("runner exposes fewer than two logical CPUs");
        }
        let app_cpu = 0;
        let polling_cpu = logical_cpus - 1;
        if let Err(error) = pin_current_thread(app_cpu) {
            return inconclusive_sqpoll(format!("cannot pin benchmark thread: {error}"));
        }
        if let Err(error) = probe_opcode(opcode::WriteFixed::CODE) {
            return inconclusive_sqpoll(format!("WRITE_FIXED unavailable: {error}"));
        }

        let mut baseline_latencies = Vec::new();
        let mut sqpoll_latencies = Vec::new();
        let mut baseline_elapsed = Duration::ZERO;
        let mut sqpoll_elapsed = Duration::ZERO;
        let mut baseline_cpu = Duration::ZERO;
        let mut sqpoll_cpu = Duration::ZERO;
        let mut baseline_ticks = CpuTicks::default();
        let mut sqpoll_ticks = CpuTicks::default();

        for batch in 0..SQPOLL_BATCHES {
            let order = if batch % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            };
            for enabled in order {
                match run_write_batch(enabled, polling_cpu, SQPOLL_OPS_PER_BATCH) {
                    Ok(measured) => {
                        if enabled {
                            sqpoll_latencies.extend(measured.latencies_ns);
                            sqpoll_elapsed += measured.elapsed;
                            sqpoll_cpu += measured.cpu;
                            sqpoll_ticks += measured.polling_cpu_ticks;
                        } else {
                            baseline_latencies.extend(measured.latencies_ns);
                            baseline_elapsed += measured.elapsed;
                            baseline_cpu += measured.cpu;
                            baseline_ticks += measured.polling_cpu_ticks;
                        }
                    }
                    Err(error) if enabled => {
                        return inconclusive_sqpoll(format!(
                            "SQPOLL setup or write failed: {error}"
                        ));
                    }
                    Err(error) => {
                        return inconclusive_sqpoll(format!("baseline write failed: {error}"));
                    }
                }
            }
        }

        let baseline = summarize(baseline_latencies, baseline_elapsed, baseline_cpu);
        let sqpoll = summarize(sqpoll_latencies, sqpoll_elapsed, sqpoll_cpu);
        let latency_change = percent_change(baseline.mean_us, sqpoll.mean_us);
        let throughput_change = percent_change(baseline.throughput_ops_s, sqpoll.throughput_ops_s);
        // One application CPU plus one SQ polling CPU versus one application
        // CPU for the ordinary ring.
        let per_reserved_core_change =
            percent_change(baseline.throughput_ops_s, sqpoll.throughput_ops_s / 2.0);
        SqpollResult {
            status: "measured",
            reason: None,
            polling_cpu: Some(polling_cpu),
            baseline_polling_cpu_utilization_percent: baseline_ticks.utilization(),
            sqpoll_cpu_utilization_percent: sqpoll_ticks.utilization(),
            baseline: Some(baseline),
            sqpoll: Some(sqpoll),
            latency_change_percent: Some(latency_change),
            throughput_change_percent: Some(throughput_change),
            throughput_per_reserved_cpu_change_percent: Some(per_reserved_core_change),
        }
    }

    fn inconclusive_sqpoll(reason: impl Into<String>) -> SqpollResult {
        SqpollResult {
            status: "inconclusive",
            reason: Some(reason.into()),
            polling_cpu: None,
            baseline_polling_cpu_utilization_percent: None,
            sqpoll_cpu_utilization_percent: None,
            baseline: None,
            sqpoll: None,
            latency_change_percent: None,
            throughput_change_percent: None,
            throughput_per_reserved_cpu_change_percent: None,
        }
    }

    struct BatchMeasurement {
        latencies_ns: Vec<u64>,
        elapsed: Duration,
        cpu: Duration,
        polling_cpu_ticks: CpuTicks,
    }

    fn run_write_batch(
        sqpoll: bool,
        polling_cpu: usize,
        operations: usize,
    ) -> io::Result<BatchMeasurement> {
        let path = std::env::temp_dir().join(format!(
            "sqring-goal9-{}-{}-{}.wal",
            std::process::id(),
            polling_cpu,
            sqpoll
        ));
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)?;
        let mut ring = RegisteredRing::new(1024, sqpoll.then_some(polling_cpu))?;
        for _ in 0..SQPOLL_WARMUP_OPS {
            ring.write_fixed(file.as_raw_fd())?;
        }
        let before_ticks = read_cpu_ticks(polling_cpu)?;
        let before_cpu = process_cpu_time()?;
        let started = Instant::now();
        let mut latencies_ns = Vec::with_capacity(operations);
        for _ in 0..operations {
            let operation_started = Instant::now();
            ring.write_fixed(file.as_raw_fd())?;
            latencies_ns.push(duration_ns(operation_started.elapsed()));
        }
        let elapsed = started.elapsed();
        let cpu = process_cpu_time()?.saturating_sub(before_cpu);
        let after_ticks = read_cpu_ticks(polling_cpu)?;
        drop(ring);
        drop(file);
        let _ = fs::remove_file(path);
        Ok(BatchMeasurement {
            latencies_ns,
            elapsed,
            cpu,
            polling_cpu_ticks: after_ticks - before_ticks,
        })
    }

    fn measure_zero_copy(wal: &[u8], snapshot: &[u8]) -> ZeroCopyResult {
        if let Err(error) = probe_opcode(opcode::SendZc::CODE) {
            return ZeroCopyResult {
                status: "inconclusive",
                reason: Some(format!("SEND_ZC unavailable: {error}")),
                rows: Vec::new(),
            };
        }
        let mut rows = Vec::new();
        match measure_send_row("wal_frame", wal, WAL_SENDS_PER_BATCH) {
            Ok(row) => rows.push(row),
            Err(error) => {
                return ZeroCopyResult {
                    status: "inconclusive",
                    reason: Some(format!("WAL send benchmark failed: {error}")),
                    rows,
                };
            }
        }
        match measure_send_row("snapshot_image", snapshot, SNAPSHOT_SENDS_PER_BATCH) {
            Ok(row) => rows.push(row),
            Err(error) => {
                return ZeroCopyResult {
                    status: "inconclusive",
                    reason: Some(format!("snapshot send benchmark failed: {error}")),
                    rows,
                };
            }
        }
        ZeroCopyResult {
            status: "measured",
            reason: None,
            rows,
        }
    }

    fn measure_send_row(
        label: &'static str,
        payload: &[u8],
        operations_per_batch: usize,
    ) -> io::Result<SendRow> {
        let total_operations = NETWORK_BATCHES * operations_per_batch;
        let mut ordinary = SocketSender::new(payload, total_operations, false)?;
        let mut zero_copy = SocketSender::new(payload, total_operations, true)?;

        for _ in 0..operations_per_batch.min(20) {
            ordinary.send_once()?;
            zero_copy.send_once()?;
        }
        // Warmup uses separate connections so measured receivers have exact
        // byte expectations.
        ordinary.finish_warmup()?;
        zero_copy.finish_warmup()?;
        ordinary = SocketSender::new(payload, total_operations, false)?;
        zero_copy = SocketSender::new(payload, total_operations, true)?;

        let mut ordinary_latencies = Vec::with_capacity(total_operations);
        let mut zero_copy_latencies = Vec::with_capacity(total_operations);
        let mut ordinary_elapsed = Duration::ZERO;
        let mut zero_copy_elapsed = Duration::ZERO;
        let mut ordinary_cpu = Duration::ZERO;
        let mut zero_copy_cpu = Duration::ZERO;
        for batch in 0..NETWORK_BATCHES {
            let order = if batch % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            };
            for use_zc in order {
                let sender = if use_zc {
                    &mut zero_copy
                } else {
                    &mut ordinary
                };
                let before_cpu = process_cpu_time()?;
                let started = Instant::now();
                for _ in 0..operations_per_batch {
                    let operation_started = Instant::now();
                    sender.send_once()?;
                    let latency = duration_ns(operation_started.elapsed());
                    if use_zc {
                        zero_copy_latencies.push(latency);
                    } else {
                        ordinary_latencies.push(latency);
                    }
                }
                let elapsed = started.elapsed();
                let cpu = process_cpu_time()?.saturating_sub(before_cpu);
                if use_zc {
                    zero_copy_elapsed += elapsed;
                    zero_copy_cpu += cpu;
                } else {
                    ordinary_elapsed += elapsed;
                    ordinary_cpu += cpu;
                }
            }
        }
        ordinary.finish()?;
        zero_copy.finish()?;
        let ordinary_stats = summarize(ordinary_latencies, ordinary_elapsed, ordinary_cpu);
        let zero_copy_stats = summarize(zero_copy_latencies, zero_copy_elapsed, zero_copy_cpu);
        Ok(SendRow {
            payload: label,
            payload_bytes: payload.len(),
            latency_change_percent: percent_change(ordinary_stats.mean_us, zero_copy_stats.mean_us),
            throughput_change_percent: percent_change(
                ordinary_stats.throughput_ops_s,
                zero_copy_stats.throughput_ops_s,
            ),
            zero_copy_notifications: zero_copy.notifications,
            copied_fallback_notifications: zero_copy.copied_notifications,
            ordinary: ordinary_stats,
            send_zc: zero_copy_stats,
        })
    }

    struct SocketSender {
        stream: TcpStream,
        receiver: Option<thread::JoinHandle<io::Result<usize>>>,
        ring: RegisteredRing,
        use_zc: bool,
        payload_len: usize,
        expected_operations: usize,
        sent_operations: usize,
        notifications: usize,
        copied_notifications: usize,
    }

    impl SocketSender {
        fn new(payload: &[u8], expected_operations: usize, use_zc: bool) -> io::Result<Self> {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let address = listener.local_addr()?;
            let receiver = thread::spawn(move || {
                let (mut socket, _) = listener.accept()?;
                let mut buffer = vec![0_u8; 64 * 1024];
                let mut received = 0_usize;
                loop {
                    let count = socket.read(&mut buffer)?;
                    if count == 0 {
                        break;
                    }
                    received = received.saturating_add(count);
                }
                Ok(received)
            });
            let stream = TcpStream::connect(address)?;
            stream.set_nodelay(true)?;
            let mut ring = RegisteredRing::from_payload(payload, None)?;
            // Give both variants exactly the same fixed registration even
            // though ordinary SEND addresses the buffer by pointer.
            ring.buffer.copy_from_slice(payload);
            Ok(Self {
                stream,
                receiver: Some(receiver),
                ring,
                use_zc,
                payload_len: payload.len(),
                expected_operations,
                sent_operations: 0,
                notifications: 0,
                copied_notifications: 0,
            })
        }

        fn send_once(&mut self) -> io::Result<()> {
            let mut offset = 0_usize;
            while offset < self.payload_len {
                let (sent, notification, copied) = self.ring.send(
                    self.stream.as_raw_fd(),
                    offset,
                    self.payload_len - offset,
                    self.use_zc,
                )?;
                if sent == 0 {
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "zero-byte send"));
                }
                offset += sent;
                self.notifications += usize::from(notification);
                self.copied_notifications += usize::from(copied);
            }
            self.sent_operations += 1;
            Ok(())
        }

        fn finish_warmup(mut self) -> io::Result<()> {
            self.expected_operations = self.sent_operations;
            self.finish()
        }

        fn finish(&mut self) -> io::Result<()> {
            self.stream.shutdown(std::net::Shutdown::Write)?;
            let received = self
                .receiver
                .take()
                .expect("receiver exists")
                .join()
                .map_err(|_| io::Error::other("receiver thread panicked"))??;
            let expected = self
                .payload_len
                .checked_mul(self.expected_operations)
                .ok_or_else(|| io::Error::other("expected byte count overflow"))?;
            if self.sent_operations != self.expected_operations || received != expected {
                return Err(io::Error::other(format!(
                    "send accounting mismatch: operations={}/{}, bytes={received}/{expected}",
                    self.sent_operations, self.expected_operations
                )));
            }
            Ok(())
        }
    }

    struct RegisteredRing {
        ring: IoUring,
        buffer: Box<[u8]>,
    }

    impl RegisteredRing {
        fn new(size: usize, sqpoll_cpu: Option<usize>) -> io::Result<Self> {
            Self::from_payload(&vec![0x5a_u8; size], sqpoll_cpu)
        }

        fn from_payload(payload: &[u8], sqpoll_cpu: Option<usize>) -> io::Result<Self> {
            let mut builder = IoUring::builder();
            builder.setup_r_disabled();
            if let Some(cpu) = sqpoll_cpu {
                builder.setup_sqpoll(1_000).setup_sqpoll_cpu(cpu as u32);
            }
            let ring = builder.build(256)?;
            let mut restrictions = vec![
                Restriction::sqe_op(opcode::WriteFixed::CODE),
                Restriction::sqe_op(opcode::Send::CODE),
                Restriction::sqe_op(opcode::SendZc::CODE),
                Restriction::register_op(REGISTER_BUFFERS),
                Restriction::register_op(UNREGISTER_BUFFERS),
                Restriction::register_op(REGISTER_ENABLE_RINGS),
            ];
            ring.submitter().register_restrictions(&mut restrictions)?;
            ring.submitter().register_enable_rings()?;
            let mut buffer = payload.to_vec().into_boxed_slice();
            let iovec = libc::iovec {
                iov_base: buffer.as_mut_ptr().cast(),
                iov_len: buffer.len(),
            };
            unsafe { ring.submitter().register_buffers(&[iovec])? };
            Ok(Self { ring, buffer })
        }

        fn write_fixed(&mut self, fd: i32) -> io::Result<()> {
            let entry = opcode::WriteFixed::new(
                types::Fd(fd),
                self.buffer.as_ptr(),
                self.buffer.len() as u32,
                0,
            )
            .offset(0)
            .build();
            let completion = submit_one(&mut self.ring, entry)?;
            check_result(completion.result()).map(|_| ())
        }

        fn send(
            &mut self,
            fd: i32,
            offset: usize,
            len: usize,
            zero_copy: bool,
        ) -> io::Result<(usize, bool, bool)> {
            let pointer = unsafe { self.buffer.as_ptr().add(offset) };
            let entry = if zero_copy {
                opcode::SendZc::new(types::Fd(fd), pointer, len as u32)
                    .buf_index(Some(0))
                    .flags(libc::MSG_NOSIGNAL)
                    .build()
            } else {
                opcode::Send::new(types::Fd(fd), pointer, len as u32)
                    .flags(libc::MSG_NOSIGNAL)
                    .build()
            };
            let first = submit_one(&mut self.ring, entry)?;
            let sent = check_result(first.result())?;
            let mut notification = false;
            let mut copied = false;
            if zero_copy && cqueue::more(first.flags()) {
                let completion = wait_one(&mut self.ring)?;
                notification = completion.flags() & CQE_F_NOTIF != 0;
                if !notification {
                    return Err(io::Error::other("SEND_ZC lacked notification CQE"));
                }
                copied = completion.result() as u32 & NOTIF_USAGE_ZC_COPIED != 0;
            }
            Ok((sent, notification, copied))
        }
    }

    impl Drop for RegisteredRing {
        fn drop(&mut self) {
            let _ = self.ring.submitter().unregister_buffers();
        }
    }

    fn submit_one(
        ring: &mut IoUring,
        entry: io_uring::squeue::Entry,
    ) -> io::Result<io_uring::cqueue::Entry> {
        unsafe {
            ring.submission()
                .push(&entry)
                .map_err(|_| io::Error::new(io::ErrorKind::WouldBlock, "submission queue full"))?;
        }
        ring.submit_and_wait(1)?;
        ring.completion()
            .next()
            .ok_or_else(|| io::Error::other("submission produced no CQE"))
    }

    fn wait_one(ring: &mut IoUring) -> io::Result<io_uring::cqueue::Entry> {
        ring.submit_and_wait(1)?;
        ring.completion()
            .next()
            .ok_or_else(|| io::Error::other("wait produced no CQE"))
    }

    fn check_result(result: i32) -> io::Result<usize> {
        if result < 0 {
            Err(io::Error::from_raw_os_error(-result))
        } else {
            Ok(result as usize)
        }
    }

    fn probe_opcode(code: u8) -> io::Result<()> {
        let ring = IoUring::new(2)?;
        let mut probe = io_uring::Probe::new();
        ring.submitter().register_probe(&mut probe)?;
        if probe.is_supported(code) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("kernel probe lacks opcode {code}"),
            ))
        }
    }

    fn summarize(mut latencies_ns: Vec<u64>, elapsed: Duration, cpu: Duration) -> LatencyStats {
        latencies_ns.sort_unstable();
        let operations = latencies_ns.len();
        let total_ns = latencies_ns
            .iter()
            .map(|value| *value as u128)
            .sum::<u128>();
        LatencyStats {
            operations,
            mean_us: total_ns as f64 / operations as f64 / 1_000.0,
            p50_us: percentile_ns(&latencies_ns, 0.50) as f64 / 1_000.0,
            p95_us: percentile_ns(&latencies_ns, 0.95) as f64 / 1_000.0,
            p99_us: percentile_ns(&latencies_ns, 0.99) as f64 / 1_000.0,
            throughput_ops_s: operations as f64 / elapsed.as_secs_f64(),
            cpu_ms: cpu.as_secs_f64() * 1_000.0,
        }
    }

    fn percentile_ns(sorted: &[u64], percentile: f64) -> u64 {
        let index = ((sorted.len() - 1) as f64 * percentile).ceil() as usize;
        sorted[index]
    }

    fn percent_change(baseline: f64, candidate: f64) -> f64 {
        (candidate / baseline - 1.0) * 100.0
    }

    fn duration_ns(duration: Duration) -> u64 {
        u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
    }

    fn process_cpu_time() -> io::Result<Duration> {
        let mut value = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut value) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Duration::new(value.tv_sec as u64, value.tv_nsec as u32))
    }

    fn pin_current_thread(cpu: usize) -> io::Result<()> {
        let mut set = unsafe { std::mem::zeroed::<libc::cpu_set_t>() };
        unsafe {
            libc::CPU_ZERO(&mut set);
            libc::CPU_SET(cpu, &mut set);
        }
        let result =
            unsafe { libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    struct CpuTicks {
        busy: u64,
        total: u64,
    }

    impl CpuTicks {
        fn utilization(self) -> Option<f64> {
            (self.total > 0).then_some(self.busy as f64 / self.total as f64 * 100.0)
        }
    }

    impl std::ops::AddAssign for CpuTicks {
        fn add_assign(&mut self, rhs: Self) {
            self.busy = self.busy.saturating_add(rhs.busy);
            self.total = self.total.saturating_add(rhs.total);
        }
    }

    impl std::ops::Sub for CpuTicks {
        type Output = Self;

        fn sub(self, rhs: Self) -> Self::Output {
            Self {
                busy: self.busy.saturating_sub(rhs.busy),
                total: self.total.saturating_sub(rhs.total),
            }
        }
    }

    fn read_cpu_ticks(cpu: usize) -> io::Result<CpuTicks> {
        let stat = fs::read_to_string("/proc/stat")?;
        let prefix = format!("cpu{cpu} ");
        let line = stat
            .lines()
            .find(|line| line.starts_with(&prefix))
            .ok_or_else(|| io::Error::other(format!("/proc/stat lacks {prefix}")))?;
        let fields = line
            .split_whitespace()
            .skip(1)
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if fields.len() < 5 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "CPU stat has too few fields",
            ));
        }
        let total = fields.iter().sum::<u64>();
        let idle = fields[3].saturating_add(fields[4]);
        Ok(CpuTicks {
            busy: total.saturating_sub(idle),
            total,
        })
    }

    fn kernel_release() -> io::Result<String> {
        let mut uts = std::mem::MaybeUninit::<libc::utsname>::zeroed();
        if unsafe { libc::uname(uts.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let uts = unsafe { uts.assume_init() };
        let release = unsafe { std::ffi::CStr::from_ptr(uts.release.as_ptr()) };
        release
            .to_str()
            .map(str::to_owned)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}
