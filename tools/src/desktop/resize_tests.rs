//! Isolated X11 resize and client geometry checks. See README's Repository checks.
use super::*;
use std::sync::mpsc::{self, RecvTimeoutError};
use x11rb::protocol::xproto::{CreateGCAux, CreateWindowAux, Rectangle, WindowClass};

#[test]
#[ignore = "requires an isolated X11 display"]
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
            &CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .event_mask(EventMask::STRUCTURE_NOTIFY),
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
    let paint = |y, width, height| -> Result<()> {
        painter
            .poly_fill_rectangle(
                window,
                gc,
                &[Rectangle {
                    x: 0,
                    y,
                    width,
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
        paint(0, 160, 60)?;
        assert!(
            matches!(
                result.recv_timeout(Duration::from_millis(300)),
                Err(RecvTimeoutError::Timeout)
            ),
            "resize returned before the bottom strip was painted"
        );
        paint(60, 160, 60)?;
        result.recv_timeout(TIMEOUT)??;
        Ok(())
    })?;

    // Draw once, immediately on ConfigureNotify, then go idle. A listener armed
    // after the resize can miss the only complete frame.
    thread::scope(|scope| -> Result<()> {
        let resize = scope.spawn(|| desktop.resize_sync((120, 90)));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            ensure!(
                Instant::now() < deadline,
                "missing 120 × 90 ConfigureNotify"
            );
            if let Some(Event::ConfigureNotify(event)) = painter.poll_for_event()?
                && (event.width, event.height) == (120, 90)
            {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        paint(0, 120, 90)?;
        resize.join().unwrap()
    })?;

    // Resizing alone generates server damage, but the client stays silent.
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

#[test]
#[ignore = "requires isolated Xvfb with two 24-bit screens"]
fn geometry_report_tracks_the_client_inside_its_frame_on_screen_one() -> Result<()> {
    let (painter, selected_screen) = x11rb::connect(None)?;
    assert_eq!(selected_screen, 0);
    let screen = &painter.setup().roots[1];
    let create = |x, y, width, height| -> Result<_> {
        let window = painter.generate_id()?;
        painter
            .create_window(
                screen.root_depth,
                window,
                screen.root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                screen.root_visual,
                &CreateWindowAux::new().background_pixel(screen.black_pixel),
            )?
            .check()?;
        painter.map_window(window)?.check()?;
        Ok(window)
    };
    let client = create(83, 61, 80, 60)?;
    let desktop = Desktop {
        connection: connect(None)?,
        window: client,
        log: "geometry-test.log".into(),
        game: OwnedChild::spawn(Command::new("sleep").arg("60"))?,
    };
    let evidence = tempfile::tempdir()?;
    let report_path = evidence.path().join("geometry.txt");
    let expected = |x, y, width, height| {
        format!("WINDOW={client}\nX={x}\nY={y}\nWIDTH={width}\nHEIGHT={height}\nSCREEN=1\n")
    };
    let report = || -> Result<String> {
        desktop.geometry()?.write_report(&report_path)?;
        Ok(std::fs::read_to_string(&report_path)?)
    };
    let bare = xdotool(&["getwindowgeometry", "--shell", &client.to_string()])?;
    assert_eq!(report()?, format!("{bare}\n"));
    assert_eq!(report()?, expected(83, 61, 80, 60));

    let frame = create(130, 70, 180, 140)?;
    painter.reparent_window(client, frame, 7, 19)?.check()?;
    painter
        .configure_window(client, &ConfigureWindowAux::new().width(150).height(100))?
        .check()?;
    assert_eq!(report()?, expected(137, 89, 150, 100));
    let geometry = desktop.geometry()?;
    assert_eq!(geometry.origin, (137, 89));
    assert_eq!(geometry.size, (150, 100));
    assert_eq!(desktop.frame(geometry.size)?.dimensions(), (150, 100));
    Ok(())
}
