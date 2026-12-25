//! Capital gains by rate bucket, and the set-off of losses in the order the ITR does it.
//! One set of rules for the tax page, the harvesting suggestions and the ITR. Ported from
//! `app/engine/capital_gains.py`.

use std::ops::{Index, IndexMut};

use dhan_domain::{py_float_str, py_max, py_min, py_sum, string_enum};

string_enum! {
    /// How a gain is taxed: 20% short term (s.111A), short term at slab, 12.5% long term
    /// with the 112A exemption, and other 12.5% long term.
    pub enum Bucket {
        Stcg111a = "stcg_111a",
        StcgSlab = "stcg_slab",
        Ltcg112a = "ltcg_112a",
        LtcgOther = "ltcg_other_12_5",
    }
}

/// An amount per bucket.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerBucket(pub [f64; 4]);

impl Index<Bucket> for PerBucket {
    type Output = f64;
    fn index(&self, b: Bucket) -> &f64 {
        &self.0[b as usize]
    }
}

impl IndexMut<Bucket> for PerBucket {
    fn index_mut(&mut self, b: Bucket) -> &mut f64 {
        &mut self.0[b as usize]
    }
}

/// Whole rupees, so every schedule built from a figure adds up exactly: Python's
/// `Decimal(str(x)).quantize(1, ROUND_HALF_UP)`, which rounds the shortest decimal form of
/// `x`, halves away from zero. Values too large for a fraction come back as they are, and
/// non-finite ones too (Python raises for infinity and for 1e28 and above, beyond its
/// 28-digit decimal context, and gives a plain NaN for NaN).
pub fn whole_rupees(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() || x.abs() >= 1e16 {
        return if x == 0.0 { 0.0 } else { x };
    }
    let text = py_float_str(x);
    let whole = x.trunc();
    // Below 1e-4 Python writes the number in exponent form: it rounds to zero.
    let first_fraction_digit = text
        .split_once('.')
        .filter(|_| !text.contains('e'))
        .and_then(|(_, f)| f.bytes().next());
    match first_fraction_digit {
        Some(d) if d >= b'5' => whole + x.signum(),
        _ => whole,
    }
}

/// Python's `float(Decimal(str(x)).quantize(Decimal("0.0001"), rounding=ROUND_HALF_UP))` for
/// `places` decimal places: the shortest decimal form of `x`, rounded half away from zero.
/// `None` where Python raises: a figure that is not finite, or too large for 28 digits.
pub fn py_quantize(x: f64, places: u32) -> Option<f64> {
    use rust_decimal::{Decimal, RoundingStrategy};
    if !x.is_finite() {
        return None;
    }
    let text = py_float_str(x);
    let parsed = if text.contains('e') {
        Decimal::from_scientific(&text).ok()
    } else {
        text.parse::<Decimal>().ok()
    };
    let Some(d) = parsed else {
        // More than 28 decimal places: only figures far below the last place, which Python
        // quantizes to a zero of the figure's sign.
        let half_place = 0.5 / 10f64.powi(i32::try_from(places).ok()?);
        return (x.abs() < half_place).then_some(0.0_f64.copysign(x));
    };
    let rounded = d.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero);
    // Python's context holds 28 digits; a result with more raises.
    let digits = rounded
        .mantissa()
        .unsigned_abs()
        .checked_ilog10()
        .map_or(1, |l| l + 1);
    if digits
        .checked_add(places.saturating_sub(rounded.scale()))
        .is_none_or(|n| n > 28)
    {
        return None;
    }
    let out: f64 = rounded.to_string().parse().ok()?;
    Some(if out == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        out
    })
}

/// The bucket of a gain. A long-term gain taxed at slab is deemed short term (s.50AA).
pub fn bucket_for(is_short_term: bool, slab_rated: bool, exempt_eligible: bool) -> Bucket {
    if slab_rated {
        Bucket::StcgSlab
    } else if is_short_term {
        Bucket::Stcg111a
    } else if exempt_eligible {
        Bucket::Ltcg112a
    } else {
        Bucket::LtcgOther
    }
}

/// Pools after taking `loss` off them in proportion (whole rupees, the last pool taking what
/// is left), and the part of the loss they could not take. Keeps the pools' order.
fn absorb(pools: &[(Bucket, f64)], loss: f64) -> (Vec<(Bucket, f64)>, f64) {
    let total = py_sum(pools.iter().map(|p| p.1));
    let used = py_min(loss, total);
    let positive: Vec<&(Bucket, f64)> = pools.iter().filter(|p| p.1 > 0.0).collect();
    let mut left = used;
    let mut out: Vec<(Bucket, f64)> = pools.iter().map(|&(b, _)| (b, 0.0)).collect();
    for (i, &&(key, value)) in positive.iter().enumerate() {
        let take = if i == positive.len() - 1 {
            left
        } else {
            py_min(left, whole_rupees(value * used / total))
        };
        if let Some(slot) = out.iter_mut().find(|o| o.0 == key) {
            slot.1 = value - take;
        }
        left -= take;
    }
    (out, loss - used)
}

fn get(pools: &[(Bucket, f64)], b: Bucket) -> f64 {
    pools.iter().find(|p| p.0 == b).map_or(0.0, |p| p.1)
}

fn set(pools: &mut [(Bucket, f64)], updates: &[(Bucket, f64)]) {
    for &(b, v) in updates {
        if let Some(slot) = pools.iter_mut().find(|p| p.0 == b) {
            slot.1 = v;
        }
    }
}

/// A short-term class's loss set off against the other short-term class and long-term gains.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CrossSetOff {
    pub loss: f64,
    pub stcg: f64,
    pub ltcg: f64,
    pub left: f64,
}

/// What the set-off used, as Schedule CG and the tax page show it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SetOffApplied {
    pub stcl_on_stcg: f64,
    pub stcl_on_ltcg: f64,
    pub ltcl_on_ltcg: f64,
    pub cf_stcl_used: f64,
    pub cf_stcl_left: f64,
    pub cf_ltcl_used: f64,
    pub cf_ltcl_left: f64,
    /// Class-net income before crossing classes: 20% STCG, slab STCG, and all LTCG.
    pub class_stcg_111a: f64,
    pub class_stcg_slab: f64,
    pub class_ltcg: f64,
    /// Cross-class set-off of the 20% class's loss, then the slab class's.
    pub cross_from_111a: CrossSetOff,
    pub cross_from_slab: CrossSetOff,
}

/// The result of [`apply_setoff`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SetOff {
    /// Gains left in each bucket after every set-off.
    pub after: PerBucket,
    pub applied: SetOffApplied,
    /// This year's losses not set off, to carry forward.
    pub unused_stcl: f64,
    pub unused_ltcl: f64,
    /// Gains after this year's own losses, before brought-forward ones.
    pub current_year: PerBucket,
    /// Gain less loss per bucket.
    pub net: PerBucket,
}

/// Sets losses off in the order the ITR does: within a rate class; a class's net short-term
/// loss against the other short-term class, then long-term gains; then losses brought
/// forward, short-term against short-term gains, long-term against long-term gains (its only
/// use), and any short-term left against long-term gains.
pub fn apply_setoff(gains: &PerBucket, losses: &PerBucket, cf_stcl: f64, cf_ltcl: f64) -> SetOff {
    use Bucket::{Ltcg112a, LtcgOther, Stcg111a, StcgSlab};
    let mut net = PerBucket::default();
    for b in Bucket::ALL {
        net[*b] = gains[*b] - losses[*b];
    }
    let ltcg_net = [(Ltcg112a, net[Ltcg112a]), (LtcgOther, net[LtcgOther])];
    let (mut ltcg, ltcl_left) = absorb(
        &ltcg_net.map(|(b, v)| (b, py_max(0.0, v))),
        py_sum(ltcg_net.iter().map(|(_, v)| py_max(0.0, -v))),
    );
    let mut stcg = vec![
        (Stcg111a, py_max(0.0, net[Stcg111a])),
        (StcgSlab, py_max(0.0, net[StcgSlab])),
    ];
    let class_ltcg = py_sum(ltcg.iter().map(|p| p.1));
    let (class_111a, class_slab) = (stcg[0].1, stcg[1].1);

    let mut cross = [CrossSetOff::default(); 2];
    let mut stcl_left = 0.0;
    for (i, (source, other)) in [(Stcg111a, StcgSlab), (StcgSlab, Stcg111a)]
        .into_iter()
        .enumerate()
    {
        let loss = py_max(0.0, -net[source]);
        let (after_stcg, rest) = absorb(&[(other, get(&stcg, other))], loss);
        let (after_ltcg, unused) = absorb(&ltcg, rest);
        ltcg = after_ltcg;
        set(&mut stcg, &after_stcg);
        cross[i] = CrossSetOff {
            loss,
            stcg: loss - rest,
            ltcg: rest - unused,
            left: unused,
        };
        stcl_left += unused;
    }

    let stcg_loss = losses[Stcg111a] + losses[StcgSlab];
    let stcl_on_ltcg = py_sum(cross.iter().map(|c| c.ltcg));
    let ltcg_loss = losses[Ltcg112a] + losses[LtcgOther];
    let mut current_year = PerBucket::default();
    for &(b, v) in stcg.iter().chain(&ltcg) {
        current_year[b] = v;
    }

    let (stcg, stcl_rest) = absorb(&stcg, cf_stcl);
    let (ltcg, ltcl_rest) = absorb(&ltcg, cf_ltcl);
    let (ltcg, stcl_unused) = absorb(&ltcg, stcl_rest);
    let mut after = PerBucket::default();
    for &(b, v) in stcg.iter().chain(&ltcg) {
        after[b] = v;
    }

    SetOff {
        after,
        applied: SetOffApplied {
            stcl_on_stcg: stcg_loss - stcl_on_ltcg - stcl_left,
            stcl_on_ltcg,
            ltcl_on_ltcg: ltcg_loss - ltcl_left,
            cf_stcl_used: cf_stcl - stcl_unused,
            cf_stcl_left: stcl_unused,
            cf_ltcl_used: cf_ltcl - ltcl_rest,
            cf_ltcl_left: ltcl_rest,
            class_stcg_111a: class_111a,
            class_stcg_slab: class_slab,
            class_ltcg,
            cross_from_111a: cross[0],
            cross_from_slab: cross[1],
        },
        unused_stcl: stcl_left,
        unused_ltcl: ltcl_left,
        current_year,
        net,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_rupees_rounds_halves_away_from_zero() {
        for (x, want) in [
            (0.5, 1.0),
            (2.5, 3.0),
            (-0.5, -1.0),
            (2.675, 3.0),
            (0.49999999999999994, 0.0),
            (125000.4999, 125000.0),
        ] {
            assert_eq!(whole_rupees(x), want, "{x}");
        }
        assert!(whole_rupees(-0.3).is_sign_negative());
        assert!(whole_rupees(-0.0).is_sign_positive());
    }

    #[test]
    fn buckets() {
        assert_eq!(bucket_for(false, true, true), Bucket::StcgSlab);
        assert_eq!(bucket_for(true, false, true), Bucket::Stcg111a);
        assert_eq!(bucket_for(false, false, true), Bucket::Ltcg112a);
        assert_eq!(bucket_for(false, false, false), Bucket::LtcgOther);
    }
}
