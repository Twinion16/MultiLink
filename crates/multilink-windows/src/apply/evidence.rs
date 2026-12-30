//! Did the intent in the journal make what exists now? Windows routes carry
//! no owner, so this compares when and where both came into being.
use super::{Failure, Origin};

/// A change follows its intent at once. Later ones are not ours.
const AT_ONCE: u64 = 10;

/// `age` is the age in seconds of what exists now. An error means that this
/// cannot be decided, and nothing may be changed.
pub(crate) fn is_ours(intent: Origin, now: Origin, age: u64) -> Result<bool, Failure> {
    if intent.interface != now.interface {
        return Ok(false);
    }
    match (intent.boot, now.boot) {
        // Only changes that end with a restart are made, so it is not ours.
        (Some(then), Some(today)) if then != today => return Ok(false),
        (Some(_), Some(_)) if now.uptime >= intent.uptime => {}
        _ => return Err(Failure::RecoveryRequired),
    }
    let Some(made) = now.uptime.checked_sub(age) else {
        return Ok(false);
    };
    // Whole seconds: the difference can be off by one.
    Ok(made + 1 >= intent.uptime && made <= intent.uptime + AT_ONCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTENT: Origin = Origin {
        interface: 7,
        boot: Some(3),
        uptime: 1000,
    };

    fn after(seconds: u64) -> Origin {
        Origin {
            uptime: INTENT.uptime + seconds,
            ..INTENT
        }
    }

    #[test]
    fn a_change_right_after_its_intent_is_ours_even_much_later() {
        assert_eq!(is_ours(INTENT, after(0), 0), Ok(true));
        assert_eq!(is_ours(INTENT, after(5), 4), Ok(true));
        assert_eq!(is_ours(INTENT, after(90_000), 89_999), Ok(true));
        // Both numbers are whole seconds, so one can seem a second early.
        assert_eq!(is_ours(INTENT, after(500), 501), Ok(true));
    }

    #[test]
    fn older_and_recreated_ones_are_not_ours() {
        assert_eq!(is_ours(INTENT, after(500), 502), Ok(false));
        assert_eq!(is_ours(INTENT, after(500), 490), Ok(true));
        assert_eq!(is_ours(INTENT, after(500), 489), Ok(false));
        assert_eq!(is_ours(INTENT, after(500), 0), Ok(false));
        assert_eq!(is_ours(INTENT, after(500), u64::MAX), Ok(false));
    }

    #[test]
    fn nothing_of_ours_survives_a_restart_of_windows() {
        let now = Origin {
            boot: Some(4),
            ..after(5)
        };
        assert_eq!(is_ours(INTENT, now, 5), Ok(false));
    }

    #[test]
    fn another_adapter_is_not_ours() {
        let now = Origin {
            interface: 8,
            ..after(5)
        };
        assert_eq!(is_ours(INTENT, now, 5), Ok(false));
    }

    #[test]
    fn without_a_boot_number_or_with_a_running_back_clock_nothing_is_decided() {
        for (intent, now) in [(None, Some(3)), (Some(3), None), (None, None)] {
            let intent = Origin {
                boot: intent,
                ..INTENT
            };
            let now = Origin {
                boot: now,
                ..after(5)
            };
            assert_eq!(is_ours(intent, now, 5), Err(Failure::RecoveryRequired));
        }
        let now = Origin {
            uptime: 999,
            ..INTENT
        };
        assert_eq!(is_ours(INTENT, now, 0), Err(Failure::RecoveryRequired));
    }
}
