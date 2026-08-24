#![cfg(all(target_os = "linux", feature = "goal7-security-test"))]

use std::{
    io,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use io_uring::opcode;

fn serial_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: OnceLock<Mutex<()>> = OnceLock::new();
    GUARD
        .get_or_init(|| Mutex::new(()))
        .lock()
        .expect("Goal 7 test lock should not be poisoned")
}

#[test]
fn real_disallowed_nop_is_rejected_before_kernel_submission() {
    let _guard = serial_test_guard();
    let mut runtime = monoio::RuntimeBuilder::<monoio::IoUringDriver>::new()
        .build()
        .expect("forced io_uring runtime with restrictions should start");

    runtime.block_on(async {
        let before = monoio::utils::submission_policy_stats();
        let error = monoio::utils::attempt_disallowed_nop()
            .expect_err("a real NOP SQE must be rejected by the application guard");
        let after = monoio::utils::submission_policy_stats();

        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains("opcode 0"));
        assert_eq!(after.accepted, before.accepted);
        assert_eq!(after.rejected, before.rejected + 1);
        assert!(!monoio::utils::restricted_sqe_ops().contains(&opcode::Nop::CODE));
        assert!(
            !monoio::utils::restricted_sqe_ops().contains(&opcode::SendZc::CODE),
            "Goal 9's negative measurement must not admit SEND_ZC"
        );

        #[cfg(feature = "registered-buffers")]
        {
            assert!(monoio::utils::restricted_sqe_ops().contains(&opcode::ReadFixed::CODE));
            assert!(monoio::utils::restricted_sqe_ops().contains(&opcode::WriteFixed::CODE));
            assert_eq!(monoio::utils::restricted_register_ops(), &[0, 1, 12]);
        }

        #[cfg(not(feature = "registered-buffers"))]
        {
            assert!(!monoio::utils::restricted_sqe_ops().contains(&opcode::ReadFixed::CODE));
            assert!(!monoio::utils::restricted_sqe_ops().contains(&opcode::WriteFixed::CODE));
            assert_eq!(monoio::utils::restricted_register_ops(), &[12]);
        }
    });
}

#[test]
fn restricted_kernel_ring_rejects_an_application_guard_bypass() {
    let _guard = serial_test_guard();
    let mut runtime = monoio::RuntimeBuilder::<monoio::IoUringDriver>::new()
        .build()
        .expect("forced io_uring runtime with restrictions should start");

    runtime.block_on(async {
        let error = monoio::utils::attempt_kernel_bypass_nop()
            .expect_err("the kernel restriction must reject a bypassed NOP SQE");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    });
}

#[test]
fn blocked_io_uring_setup_logs_and_starts_on_legacy_driver() {
    let _guard = serial_test_guard();
    let mut child = Command::new(env!("CARGO_BIN_EXE_iouring-mcp-redis"))
        .env("SQRING_TEST_BLOCK_IO_URING_SETUP", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("server child should start");

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .expect("server child status should be readable")
        {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server did not exit after legacy fallback within five seconds");
        }
        thread::sleep(Duration::from_millis(10));
    };

    let output = child
        .wait_with_output()
        .expect("server child output should be readable");
    assert!(status.success(), "server exited with {status}");
    let stderr = String::from_utf8(output.stderr).expect("stderr should be UTF-8");
    assert!(
        stderr.contains("SQRing: io_uring_setup blocked by seccomp; falling back to legacy driver"),
        "missing fallback diagnostic in stderr: {stderr:?}"
    );
}
