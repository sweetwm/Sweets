//! deriving a monitor's scale from its size and resolution

use sweets_config::{FRACTIONAL_SCALE_DENOMINATOR, MonitorScale};

const STEPS_PER_UNIT: u16 = 4;
const MIN_STEPS: u16 = STEPS_PER_UNIT;
const MAX_STEPS: u16 = 4 * STEPS_PER_UNIT;
const MIN_LOGICAL_AREA: i64 = 800 * 480;
const MOBILE_TARGET_DPI: f64 = 135.0;
const LARGE_TARGET_DPI: f64 = 110.0;
const LARGE_MIN_DIAGONAL_INCHES: f64 = 20.0;
const MM_PER_INCH: f64 = 25.4;

/// picks the scale for a monitor of physical_size_mm running resolution
pub(crate) fn guess_monitor_scale(
    physical_size_mm: (i32, i32),
    resolution: (i32, i32),
) -> MonitorScale {
    let unscaled = MonitorScale::from_units(FRACTIONAL_SCALE_DENOMINATOR).unwrap_or_default();
    // either axis missing makes the diagonal meaningless, so a malformed EDID
    // stays unscaled rather than deriving a scale from half a measurement
    if physical_size_mm.0 <= 0 || physical_size_mm.1 <= 0 {
        return unscaled;
    }
    let diagonal_inches = diagonal(physical_size_mm) / MM_PER_INCH;
    let target_dpi = if diagonal_inches < LARGE_MIN_DIAGONAL_INCHES {
        MOBILE_TARGET_DPI
    } else {
        LARGE_TARGET_DPI
    };
    let ideal = diagonal(resolution) / diagonal_inches / target_dpi;
    (MIN_STEPS..=MAX_STEPS)
        .filter_map(|steps| {
            // every quarter step is a whole number of 1/120 units, an
            // automatic scale is always exactly representable
            let units = steps * (FRACTIONAL_SCALE_DENOMINATOR / STEPS_PER_UNIT);
            let scale = MonitorScale::from_units(units)?;
            usable(resolution, scale).then_some(scale)
        })
        .min_by(|first, second| {
            let distance = |scale: &MonitorScale| (scale.as_f64() - ideal).abs();
            distance(first).total_cmp(&distance(second))
        })
        .unwrap_or(unscaled)
}

fn diagonal(size: (i32, i32)) -> f64 {
    f64::from(size.0).hypot(f64::from(size.1))
}

fn usable(resolution: (i32, i32), scale: MonitorScale) -> bool {
    let logical = |value: i32| (f64::from(value) / scale.as_f64()).round() as i64;
    logical(resolution.0) * logical(resolution.1) >= MIN_LOGICAL_AREA
}

#[cfg(test)]
mod tests {
    use super::guess_monitor_scale;

    fn scale(size_mm: (i32, i32), resolution: (i32, i32)) -> f64 {
        guess_monitor_scale(size_mm, resolution).as_f64()
    }

    #[test]
    fn common_panels_match_the_scale_gnome_picks() {
        // the development rig, measured from its own EDID
        assert_eq!(scale((700, 400), (3840, 2160)), 1.25);
        assert_eq!(scale((600, 340), (2560, 1440)), 1.0);

        // Mutter's own table, so a divergence here is a real behavior change
        assert_eq!(scale((509, 286), (1920, 1080)), 1.0);
        assert_eq!(scale((509, 286), (3840, 2160)), 1.75);
        assert_eq!(scale((598, 336), (3840, 2160)), 1.5);
        assert_eq!(scale((286, 179), (2560, 1600)), 1.75);
        assert_eq!(scale((303, 202), (2400, 1600)), 1.5);
        assert_eq!(scale((260, 170), (2736, 1824)), 2.0);
    }

    #[test]
    fn an_unusable_scale_is_never_chosen() {
        assert_eq!(scale((65, 129), (720, 1440)), 1.5);
    }

    #[test]
    fn a_monitor_reporting_no_size_stays_unscaled() {
        // every nested and headless output lands here
        assert_eq!(scale((0, 0), (1920, 1080)), 1.0);
        // one axis missing is a malformed EDID, not a very narrow monitor
        assert_eq!(scale((0, 400), (1920, 1080)), 1.0);
        assert_eq!(scale((700, 0), (1920, 1080)), 1.0);
    }
}
