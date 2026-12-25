//! Where a goal is heading with a monthly amount and an assumed yearly growth. Ported from
//! `app/engine/goal_projection.py`.

use jiff::civil::Date;

use crate::calendar_months;

/// How a goal stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalStatus {
    Reached,
    OnTrack,
    Behind,
}

impl GoalStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            GoalStatus::Reached => "REACHED",
            GoalStatus::OnTrack => "ON_TRACK",
            GoalStatus::Behind => "BEHIND",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GoalProjection {
    /// The value on the target date.
    pub projected: f64,
    pub status: GoalStatus,
    /// The extra monthly amount that closes the gap; `None` when there is no gap or no month.
    pub extra_monthly: Option<f64>,
}

/// The goal's value on `target_date` from `current`, adding `monthly` each month and growing
/// at `return_pct` a year. `None` where Python computes a complex number (a return below
/// -100%) or the figures are not finite.
pub fn project(
    current: f64,
    monthly: f64,
    return_pct: f64,
    target: f64,
    target_date: Date,
    today: Date,
) -> Option<GoalProjection> {
    let months = f64::from(calendar_months(today, target_date));
    let rate = (1.0 + return_pct / 100.0).powf(1.0 / 12.0) - 1.0;
    let growth = (1.0 + rate).powf(months);
    let per_rupee = if rate == 0.0 {
        months
    } else {
        (growth - 1.0) / rate
    }; // 1 added every month
    let projected = current * growth + monthly * per_rupee;
    if !(projected.is_finite() && target.is_finite() && current.is_finite()) {
        return None;
    }
    if current >= target {
        return Some(GoalProjection {
            projected,
            status: GoalStatus::Reached,
            extra_monthly: None,
        });
    }
    let gap = target - projected;
    if gap <= 0.005 {
        return Some(GoalProjection {
            projected,
            status: GoalStatus::OnTrack,
            extra_monthly: None,
        });
    }
    let extra = (per_rupee != 0.0).then(|| gap / per_rupee);
    if extra.is_some_and(|e| !e.is_finite()) {
        return None;
    }
    Some(GoalProjection {
        projected,
        status: GoalStatus::Behind,
        extra_monthly: extra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn p(current: f64, monthly: f64, return_pct: f64, target_date: Date) -> GoalProjection {
        project(
            current,
            monthly,
            return_pct,
            200000.0,
            target_date,
            date(2026, 1, 15),
        )
        .unwrap()
    }

    const YEAR: Date = date(2027, 1, 15);

    // Ported from tests/unit/test_goal_projection.py, with Python's exact values.
    #[test]
    fn projections_match_python() {
        assert_eq!(
            p(100000.0, 0.0, 10.0, YEAR),
            GoalProjection {
                projected: 110000.00000000003,
                status: GoalStatus::Behind,
                extra_monthly: Some(7176.7263860133635)
            }
        );
        assert_eq!(
            p(100000.0, 5000.0, 0.0, YEAR),
            GoalProjection {
                projected: 160000.0,
                status: GoalStatus::Behind,
                extra_monthly: Some(3333.3333333333335)
            }
        );
        assert_eq!(
            p(100000.0, 3333.33, 12.0, YEAR).extra_monthly,
            Some(3625.1181520275004)
        );
        assert_eq!(
            p(250000.0, 0.0, 0.0, YEAR),
            GoalProjection {
                projected: 250000.0,
                status: GoalStatus::Reached,
                extra_monthly: None
            }
        );
        assert_eq!(
            p(100000.0, 5000.0, 10.0, date(2025, 1, 1)),
            GoalProjection {
                projected: 100000.0,
                status: GoalStatus::Behind,
                extra_monthly: None
            }
        );
        assert_eq!(
            p(100000.0, 12000.0, 7.5, date(2031, 7, 31)),
            GoalProjection {
                projected: 1118573.7030707165,
                status: GoalStatus::OnTrack,
                extra_monthly: None
            }
        );
    }

    #[test]
    fn the_extra_amount_closes_the_gap() {
        let behind = p(100000.0, 5000.0, 0.0, YEAR);
        assert_eq!(
            p(100000.0, 5000.0 + behind.extra_monthly.unwrap(), 0.0, YEAR).status,
            GoalStatus::OnTrack
        );
        let grown = p(100000.0, 0.0, 12.0, YEAR);
        assert!(
            (p(100000.0, grown.extra_monthly.unwrap(), 12.0, YEAR).projected - 200000.0).abs()
                < 1.0
        );
        assert_eq!(
            project(1.0, 1.0, -150.0, 2.0, YEAR, date(2026, 1, 15)),
            None
        );
    }
}
