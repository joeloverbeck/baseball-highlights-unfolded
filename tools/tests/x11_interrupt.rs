//! An interrupt while the harness waits for the isolated X11 display ends the wait as
//! the interrupt, not as a display it could not reach. This test interrupts its own
//! process, so it has a test binary to itself.
use baseball_tools::desktop::connect;
use std::{process::Command, thread, time::Duration};
use unfolded_dev_tools::process::install_interrupt_handler;

#[test]
fn an_interrupt_during_the_display_retry_is_reported_as_the_interrupt() {
    install_interrupt_handler().unwrap();
    // Interrupt once the retry has already failed to connect at least once.
    let interrupter = thread::spawn(|| {
        thread::sleep(Duration::from_millis(400));
        let status = Command::new("kill")
            .args(["-INT", &std::process::id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    });
    // No server listens on this display, so every attempt is refused at once.
    let error = connect(Some(":58431")).expect_err("no display to connect to");
    interrupter.join().unwrap();
    assert_eq!(
        format!("{error:#}"),
        "interrupted; no complete result is claimed"
    );
}
