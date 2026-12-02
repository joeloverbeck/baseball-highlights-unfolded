//! Run with `xvfb-run -a cargo test -p baseball-tools --lib resize_tests -- --ignored`.
use super::*;
use std::sync::mpsc::{self, RecvTimeoutError};
use x11rb::protocol::xproto::{CreateGCAux, CreateWindowAux, Rectangle, WindowClass};

#[test]
#[ignore = "requires an isolated X11 display and xdotool"]
fn resize_waits_for_the_client_to_paint_the_bottom_strip() -> Result<()> {
    let (painter, screen) = x11rb::connect(None)?;
    let screen = &painter.setup().roots[screen];
    let window = painter.generate_id()?;
    painter
        .create_window(
            screen.root_depth,
            window,
            screen.root,
            0,
            0,
            80,
            60,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().background_pixel(screen.black_pixel),
        )?
        .check()?;
    painter.map_window(window)?.check()?;
    let gc = painter.generate_id()?;
    painter
        .create_gc(
            gc,
            window,
            &CreateGCAux::new().foreground(screen.white_pixel),
        )?
        .check()?;
    let paint = |y, height| -> Result<()> {
        painter
            .poly_fill_rectangle(
                window,
                gc,
                &[Rectangle {
                    x: 0,
                    y,
                    width: 160,
                    height,
                }],
            )?
            .check()?;
        Ok(())
    };

    let connection = connect(None)?;
    connection.damage_query_version(1, 1)?.reply()?;
    // The test owns the window and controls every draw. Desktop also owns a child.
    let desktop = Desktop {
        connection,
        window,
        log: "resize-test.log".into(),
        game: OwnedChild::spawn(Command::new("sleep").arg("60"))?,
    };
    let (done, result) = mpsc::channel();
    thread::scope(|scope| -> Result<()> {
        scope.spawn(|| {
            done.send(desktop.resize_sync((160, 120))).unwrap();
        });
        wait_for("the test window to resize", TIMEOUT, || {
            let geometry = painter.get_geometry(window)?.reply()?;
            Ok(((geometry.width, geometry.height) == (160, 120)).then_some(()))
        })?;
        paint(0, 60)?;
        assert!(
            matches!(
                result.recv_timeout(Duration::from_millis(300)),
                Err(RecvTimeoutError::Timeout)
            ),
            "resize returned before the bottom strip was painted"
        );
        paint(60, 60)?;
        result.recv_timeout(TIMEOUT)??;
        Ok(())
    })?;

    // A second resize generates server damage, but the client stays silent.
    let error = desktop.resize_sync((200, 150)).unwrap_err().to_string();
    assert!(
        error.contains("Timed out")
            && error.contains("200")
            && error.contains("150")
            && error.contains("redraw"),
        "{error}"
    );
    Ok(())
}
