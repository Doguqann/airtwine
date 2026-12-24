//! When a battery is worth telling someone about. The same for both sides.

use crate::proto::Battery;

const LOW: [u32; 2] = [20, 10];
const HIGH: u32 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryAlert {
    Low,
    /// A good moment to unplug it, for people who care about its age.
    High,
    Full,
    Hot,
}

/// Compares with what the other device said before. `None` the first time.
pub fn battery_alert(before: Option<Battery>, now: Battery) -> Option<BatteryAlert> {
    let was = |check: fn(&Battery) -> bool| before.as_ref().is_some_and(check);
    if now.hot && !was(|old| old.hot) {
        return Some(BatteryAlert::Hot);
    }
    if !now.charging {
        let fell = |limit: &u32| {
            now.percent <= *limit && before.is_none_or(|old| old.charging || old.percent > *limit)
        };
        return LOW.iter().any(fell).then_some(BatteryAlert::Low);
    }
    // Only while it climbs: whoever plugs in at 90% knows.
    let rose = |limit: u32| now.percent >= limit && before.is_some_and(|old| old.percent < limit);
    if rose(100) {
        return Some(BatteryAlert::Full);
    }
    rose(HIGH).then_some(BatteryAlert::High)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_once_when_a_limit_is_crossed() {
        let state = |percent, charging, hot| Battery {
            percent,
            charging,
            hot,
        };
        let steps = [
            (state(15, false, false), Some(BatteryAlert::Low)),
            (state(14, false, false), None),
            (state(10, false, false), Some(BatteryAlert::Low)),
            (state(10, true, false), None),
            (state(79, true, false), None),
            (state(80, true, false), Some(BatteryAlert::High)),
            (state(81, true, true), Some(BatteryAlert::Hot)),
            (state(99, true, true), None),
            (state(100, true, false), Some(BatteryAlert::Full)),
            (state(100, true, false), None),
            (state(100, false, false), None),
            (state(21, false, false), None),
            (state(20, false, false), Some(BatteryAlert::Low)),
        ];
        let mut before = None;
        for (now, expected) in steps {
            assert_eq!(battery_alert(before, now), expected, "at {now:?}");
            before = Some(now);
        }
        assert_eq!(battery_alert(None, state(90, true, false)), None);
    }
}
