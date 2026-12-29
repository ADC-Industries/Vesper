//! GPU errors and device loss (a separate test binary: losing the device on purpose must not
//! disturb the other render tests, which share the process's device).

use model::{Color, Layer};
use render::{LayerContent, Renderer, RendererOptions, ScreenConfig};
use std::sync::{Mutex, MutexGuard};

/// The tests here change the process's shared device: one at a time.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn fill(c: Color) -> [LayerContent<'static>; 1] {
    [LayerContent::color(Layer::Slide, c)]
}

const RED: Color = Color::rgb(1.0, 0.0, 0.0);
const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);
const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);

/// A submit that reports a GPU error queues nothing: the next frame waited for is the next
/// one submitted, not the failed one (A02-1).
#[test]
fn a_submit_that_fails_queues_no_frame_for_readback() {
    let _g = serial();
    let mut r = Renderer::new(RendererOptions::default()).expect("renderer");
    let mut screen = r.create_screen(ScreenConfig::opaque(32, 18));
    r.submit(&mut screen, &fill(RED)).unwrap();
    assert_eq!(
        r.wait(&mut screen).unwrap().unwrap().pixel(4, 4),
        [255, 0, 0, 255]
    );

    r.raise_gpu_error_for_tests("out of memory (simulated)");
    let e = r.submit(&mut screen, &fill(GREEN)).unwrap_err();
    assert!(format!("{e:#}").contains("simulated"), "{e:#}");
    assert_eq!(screen.pending(), 0, "the failed frame is not in flight");
    assert!(r.wait(&mut screen).unwrap().is_none());

    r.submit(&mut screen, &fill(BLUE)).unwrap();
    let f = r.wait(&mut screen).unwrap().unwrap();
    assert_eq!(f.pixel(4, 4), [0, 0, 255, 255], "the frame just submitted");
}

/// A thread that keeps its own GPU errors: they fail its own submit and nobody else's, and
/// the others' errors don't fail its.
#[test]
fn errors_of_a_renderer_beside_the_live_one_stay_with_it() {
    let _g = serial();
    let mut live = Renderer::new(RendererOptions::default()).expect("renderer");
    let mut screen = live.create_screen(ScreenConfig::opaque(32, 18));
    let (to_live, from_other) = std::sync::mpsc::channel();
    let (to_other, from_live) = std::sync::mpsc::channel();
    let other = std::thread::spawn(move || {
        render::keep_own_errors();
        let mut r = Renderer::new(RendererOptions::default()).expect("renderer");
        r.raise_gpu_error_for_tests("the other's (simulated)");
        to_live.send(()).unwrap();
        from_live.recv().unwrap();
        let e = r.render_layers((16, 16), &fill(RED)).unwrap_err();
        assert!(format!("{e:#}").contains("the other's"), "{e:#}");
        assert!(!format!("{e:#}").contains("the live one's"), "{e:#}");
        r.render_layers((16, 16), &fill(RED)).unwrap();
    });
    from_other.recv().unwrap();
    live.submit(&mut screen, &fill(RED)).expect("not its error");
    live.wait(&mut screen).unwrap().unwrap();
    live.raise_gpu_error_for_tests("the live one's (simulated)");
    to_other.send(()).unwrap();
    other.join().unwrap();
    let e = live.submit(&mut screen, &fill(RED)).unwrap_err();
    assert!(format!("{e:#}").contains("the live one's"), "{e:#}");
}

/// After the device is lost, the renderer moves to a new device and its screens render
/// again (A02-2).
#[test]
fn a_lost_device_is_replaced_and_screens_render_again() {
    let _g = serial();
    let mut r = Renderer::new(RendererOptions::default()).expect("renderer");
    let mut screen = r.create_screen(ScreenConfig::opaque(32, 18));
    r.submit(&mut screen, &fill(RED)).unwrap();
    r.wait(&mut screen).unwrap().unwrap();
    let before = r.render_layers((16, 16), &fill(RED)).unwrap();
    assert_eq!(before.pixel(2, 2), [255, 0, 0, 255]);

    r.lose_device_for_tests();
    assert!(r.is_lost());
    // The engine's periodic check: the device is replaced and every cache dropped.
    assert!(r.recover().unwrap());
    assert!(!r.is_lost());
    assert!(!r.recover().unwrap(), "nothing more to do");

    // The screen made on the old device is made again on the new one by its next submit.
    r.submit(&mut screen, &fill(GREEN)).unwrap();
    let f = r.wait(&mut screen).unwrap().unwrap();
    assert_eq!(f.pixel(4, 4), [0, 255, 0, 255]);
    let after = r.render_layers((16, 16), &fill(BLUE)).unwrap();
    assert_eq!(after.pixel(2, 2), [0, 0, 255, 255]);

    // A renderer that never calls `recover` heals in `submit`.
    let mut other = Renderer::new(RendererOptions::default()).expect("renderer");
    let mut s2 = other.create_screen(ScreenConfig::opaque(8, 8));
    other.lose_device_for_tests();
    other.submit(&mut s2, &fill(RED)).unwrap();
    assert_eq!(
        other.wait(&mut s2).unwrap().unwrap().pixel(1, 1),
        [255, 0, 0, 255]
    );
    // ... and so do renderers made after the loss.
    let mut late = Renderer::new(RendererOptions::default()).expect("renderer");
    assert!(!late.is_lost());
    assert_eq!(
        late.render_layers((8, 8), &fill(GREEN))
            .unwrap()
            .pixel(1, 1),
        [0, 255, 0, 255]
    );
}

/// D03-7: a frame still in flight on a device the renderer has since replaced (another
/// screen's submit noticed the loss first) is dropped by `wait`, not waited for forever.
#[test]
fn waiting_on_a_frame_from_a_replaced_device_does_not_hang() {
    let _g = serial();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut r = Renderer::new(RendererOptions::default()).expect("renderer");
        let mut one = r.create_screen(ScreenConfig::opaque(16, 16));
        let mut two = r.create_screen(ScreenConfig::opaque(16, 16));
        r.submit(&mut one, &fill(RED)).unwrap();
        r.lose_device_for_tests();
        // Screen two's submit replaces the device; screen one's frame was mapped on the old.
        r.submit(&mut two, &fill(GREEN)).unwrap();
        let dropped = r.wait(&mut one).unwrap();
        let two_frame = r.wait(&mut two).unwrap().map(|f| f.pixel(1, 1));
        // Screen one renders again on the new device.
        r.submit(&mut one, &fill(BLUE)).unwrap();
        let again = r.wait(&mut one).unwrap().map(|f| f.pixel(1, 1));
        let _ = tx.send((dropped.is_none(), two_frame, again));
    });
    let (dropped, two, again) = rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("wait hung on a frame of the replaced device");
    assert!(dropped);
    assert_eq!(two, Some([0, 255, 0, 255]));
    assert_eq!(again, Some([0, 0, 255, 255]));
}

/// E03-1: a device replaced by a screen's submit (not by an explicit `recover`) moves the
/// device generation, so a caller that renders only on change sees that the frames other
/// screens had in flight were dropped and draws those screens again.
#[test]
fn a_device_replaced_by_a_submit_moves_the_generation() {
    let _g = serial();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut r = Renderer::new(RendererOptions::default()).expect("renderer");
        let mut one = r.create_screen(ScreenConfig::opaque(16, 16));
        let mut two = r.create_screen(ScreenConfig::opaque(16, 16));
        let start = r.device_generation();
        r.submit(&mut one, &fill(RED)).unwrap();
        r.lose_device_for_tests();
        r.submit(&mut two, &fill(GREEN)).unwrap();
        let dropped = r.wait(&mut one).unwrap().is_none();
        let moved = r.device_generation() != start;
        // The explicit check afterwards finds nothing to do: only the generation tells.
        let recovered_again = r.recover().unwrap();
        let _ = tx.send((dropped, moved, recovered_again));
    });
    let (dropped, moved, recovered_again) = rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("test hung");
    assert!(dropped, "screen one's frame was lost with the device");
    assert!(moved, "the generation moved with the replacement");
    assert!(!recovered_again);
}

/// A device made on request is the process's own: the one that is there, else a new one, which
/// the renderers made afterwards take too.
#[test]
fn a_device_made_on_request_is_the_processs_one() {
    let _g = serial();
    let (made, _, adapter) = render::make_process_device().expect("a device");
    let (there, _, _) = render::process_device().expect("the process's device");
    assert!(made == there);
    assert!(!adapter.name.is_empty());
    let r = Renderer::new(RendererOptions::default()).expect("renderer");
    drop(r);
    assert!(render::process_device().expect("still there").0 == made);
}
