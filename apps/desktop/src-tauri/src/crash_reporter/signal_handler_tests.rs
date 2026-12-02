use super::signal_handler;
use std::io::Write as _;

/// A v2 file, the format before the fault record: still read, so a crash just before an
/// update isn't lost to the updated build.
#[test]
fn raw_crash_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crash-report.raw");

    // Manually write a raw crash file in the expected format
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(b"CMCR").unwrap(); // magic
    f.write_all(&2u32.to_le_bytes()).unwrap(); // version
    f.write_all(&11i32.to_le_bytes()).unwrap(); // signal (SIGSEGV)
    let addresses: Vec<u64> = vec![0x1000, 0x2000, 0x3000];
    f.write_all(&(addresses.len() as u32).to_le_bytes()).unwrap(); // frame count
    f.write_all(&0x1_0000_0000u64.to_le_bytes()).unwrap(); // main-image load address
    for addr in &addresses {
        f.write_all(&addr.to_le_bytes()).unwrap();
    }
    // App version (32 bytes, zero-padded)
    let mut version_buf = [0u8; 32];
    let version = b"0.8.2";
    version_buf[..version.len()].copy_from_slice(version);
    f.write_all(&version_buf).unwrap();
    drop(f);

    let crash = signal_handler::read_raw_crash(&path).unwrap();
    assert_eq!(crash.signal, 11);
    assert_eq!(crash.frames, vec![0x1000, 0x2000, 0x3000]);
    // Without this the absolute addresses are meaningless off-machine (ASLR).
    assert_eq!(crash.image_base, 0x1_0000_0000);
    assert_eq!(crash.image_size, 0);
    assert_eq!(crash.fault, None, "a v2 file has no fault record");
    assert_eq!(crash.app_version, "0.8.2");
}

#[test]
fn raw_crash_v3_carries_the_fault_record() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crash-report.raw");
    std::fs::write(&path, super::platform::sample_raw_crash()).unwrap();

    let crash = signal_handler::read_raw_crash(&path).unwrap();
    assert_eq!(crash.signal, libc::SIGSEGV);
    assert_eq!(crash.image_base, 0x1_0000_0000);
    assert_eq!(crash.image_size, 0x10_0000);
    assert_eq!(
        crash.fault,
        Some(signal_handler::FaultRecord {
            address: 0x10,
            pc: 0x1_0000_0f00,
            si_code: 1,
            on_main_thread: Some(true),
        })
    );
    assert_eq!(crash.frames.len(), 4);
    assert_eq!(crash.app_version, "0.1.0");
}

/// The end-to-end proof that the handler records where a real fault happened: a child process
/// installs the real handler and reads address 0x10 on a background thread.
#[test]
fn a_real_segfault_records_its_address_instruction_and_thread() {
    const TEST_PATH: &str =
        "crash_reporter::signal_handler_tests::a_real_segfault_records_its_address_instruction_and_thread";
    const CHILD_DIR_ENV: &str = "CMDR_TEST_SEGFAULT_CHILD_DIR";

    if let Some(dir) = crate::native_text::env_path(CHILD_DIR_ENV) {
        signal_handler::install(&dir.join("crash-report.raw"));
        std::thread::spawn(|| {
            // SAFETY: none: reading an unmapped address is the crash under test.
            let byte = unsafe { std::ptr::read_volatile(std::ptr::without_provenance::<u8>(0x10)) };
            std::hint::black_box(byte);
        })
        .join()
        .ok();
        unreachable!("the child crashed above");
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let exe = std::env::current_exe().expect("current test binary");
    let output = std::process::Command::new(exe)
        .args(["--exact", TEST_PATH, "--nocapture", "--test-threads=1"])
        .env(CHILD_DIR_ENV, dir.path())
        .output()
        .expect("re-launch the test binary");
    assert!(
        !output.status.success(),
        "the child must crash.\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let crash =
        signal_handler::read_raw_crash(&dir.path().join("crash-report.raw")).expect("the child left its record");
    assert_eq!(crash.signal, libc::SIGSEGV);
    let fault = crash.fault.expect("a v3 record");
    assert_eq!(fault.address, 0x10, "si_addr is the address the read touched");
    assert_eq!(fault.on_main_thread, Some(false), "the fault was on a spawned thread");
    assert_ne!(fault.pc, 0, "the interrupted instruction is recorded");
    #[cfg(target_os = "macos")]
    {
        assert_ne!(crash.image_base, 0);
        assert!(crash.image_size > 0, "the main image's extent is known");
        assert!(
            fault.pc >= crash.image_base && fault.pc - crash.image_base < crash.image_size,
            "the faulting read is in our own code, inside the recorded extent"
        );
    }
}

#[test]
fn raw_crash_bad_magic_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crash-report.raw");

    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(b"BAAD").unwrap();
    f.write_all(&[0u8; 52]).unwrap(); // fill to minimum size
    drop(f);

    assert!(signal_handler::read_raw_crash(&path).is_none());
    assert!(!path.exists(), "bad magic file should be deleted");
}

#[test]
fn raw_crash_too_small_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crash-report.raw");

    std::fs::write(&path, b"tiny").unwrap();
    assert!(signal_handler::read_raw_crash(&path).is_none());
    assert!(!path.exists());
}

#[test]
fn raw_crash_truncated_frames_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crash-report.raw");

    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(b"CMCR").unwrap();
    f.write_all(&2u32.to_le_bytes()).unwrap();
    f.write_all(&11i32.to_le_bytes()).unwrap();
    f.write_all(&100u32.to_le_bytes()).unwrap(); // claims 100 frames
    f.write_all(&0u64.to_le_bytes()).unwrap(); // image base
    f.write_all(&[0u8; 32]).unwrap(); // but only has version field, no frame data
    drop(f);

    assert!(signal_handler::read_raw_crash(&path).is_none());
    assert!(!path.exists());
}
