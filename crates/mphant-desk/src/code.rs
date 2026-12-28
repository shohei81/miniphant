//! How large a code for a camera is drawn.

/// Light modules around a code, without which some cameras never find it.
const QUIET: u32 = 4;
/// Pixels of the screen for a module at least: with fewer a camera has to come
/// close.
const LEAST: u32 = 3;

/// The side of the white tile a code `modules` wide stands on: `most` where
/// there is `room` for that, else what there is, down to what a camera reads
/// with ease. `scale` is how many pixels of the screen a point has.
pub fn code_tile(most: f64, room: f64, modules: u32, scale: f64) -> f64 {
    let least = f64::from((modules + 2 * QUIET) * LEAST) / scale;
    let least = least.ceil();
    room.min(most).max(least.min(most)).floor()
}

/// The side of one module on a tile, in pixels of the screen, a whole number of
/// them: as large as leaves the quiet modules around the code, and some air on a
/// large tile.
pub fn code_module(tile: f64, modules: u32, scale: f64) -> u32 {
    let modules = modules.max(1);
    let code = (tile - 40.0).max(tile * 0.9) * scale / f64::from(modules);
    let quiet = tile * scale / f64::from(modules + 2 * QUIET);
    (code.min(quiet) as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_shrinks_with_the_room_as_far_as_a_camera_reads_it_with_ease() {
        for scale in [1.0, 2.0] {
            for modules in [41, 45, 49, 53] {
                assert_eq!(code_tile(280.0, 900.0, modules, scale), 280.0);
                assert_eq!(code_tile(280.0, 220.0, modules, scale), 220.0);
                for room in [-50.0, 0.0, 120.0, 200.0, 280.0] {
                    let tile = code_tile(280.0, room, modules, scale);
                    let module = code_module(tile, modules, scale);
                    assert!(module >= LEAST, "{modules} in {room}: {module}");
                    let quiet = tile * scale - f64::from(modules * module);
                    assert!(
                        quiet >= f64::from(2 * QUIET * module),
                        "{modules} in {room}"
                    );
                }
            }
        }
    }
}
