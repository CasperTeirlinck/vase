use super::*;

#[test]
fn a_scaled_monitor_shrinks_towards_its_corner_and_back() {
    // A 4K laptop at 250%, with a 1080p screen at 100% to its right.
    let laptop = Rect::new(0.0, 0.0, 3840.0, 2400.0);
    let external = Rect::new(3840.0, 0.0, 1920.0, 1080.0);
    let logical_laptop = scale_about(laptop, laptop, 1.0 / 2.5);
    assert_eq!(logical_laptop, Rect::new(0.0, 0.0, 1536.0, 960.0));
    assert_eq!(scale_about(external, external, 1.0), external);

    // A window on the right half of the laptop lands on the laptop again, and on the same pixels.
    let window = Rect::new(1920.0, 100.0, 1920.0, 2300.0);
    let shrunk = scale_about(window, laptop, 1.0 / 2.5);
    assert_eq!(distance(shrunk, logical_laptop), 0.0);
    assert!(distance(shrunk, external) > 0.0);
    assert_eq!(scale_about(shrunk, laptop, 2.5), window);
}
