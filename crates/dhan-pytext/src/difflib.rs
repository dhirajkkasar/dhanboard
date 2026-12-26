//! Python's `difflib.SequenceMatcher(None, a, b).ratio()` over the characters of two
//! strings, with its automatic junk heuristic.

use std::collections::HashMap;

struct Matcher<'a> {
    a: &'a [char],
    b: &'a [char],
    /// Where each character of `b` is, popular ones left out.
    b2j: HashMap<char, Vec<usize>>,
}

impl<'a> Matcher<'a> {
    fn new(a: &'a [char], b: &'a [char]) -> Matcher<'a> {
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, c) in b.iter().enumerate() {
            b2j.entry(*c).or_default().push(i);
        }
        // autojunk: in a long `b`, a character on more than 1% of it is left out.
        let n = b.len();
        if n >= 200 {
            let ntest = n / 100 + 1;
            b2j.retain(|_, idxs| idxs.len() <= ntest);
        }
        Matcher { a, b, b2j }
    }

    fn longest(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
        let (a, b) = (self.a, self.b);
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for (i, c) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut next: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(c) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = j
                        .checked_sub(1)
                        .and_then(|p| j2len.get(&p))
                        .copied()
                        .unwrap_or(0)
                        + 1;
                    next.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = next;
        }
        // Popular characters are not junk: the match grows over them.
        while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && a[besti + bestsize] == b[bestj + bestsize]
        {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    fn matched(&self) -> usize {
        let mut queue = vec![(0, self.a.len(), 0, self.b.len())];
        let mut total = 0;
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.longest(alo, ahi, blo, bhi);
            if k > 0 {
                total += k;
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        total
    }
}

/// `SequenceMatcher(None, a, b).ratio()`.
pub fn sequence_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    let m = Matcher::new(&a, &b).matched();
    #[allow(clippy::cast_precision_loss)] // string lengths
    {
        2.0 * m as f64 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::sequence_ratio;

    #[test]
    fn matches_python() {
        // Values from Python 3.13's difflib.
        assert!((sequence_ratio("abcd", "bcde") - 0.75).abs() < 1e-12);
        assert!((sequence_ratio("", "") - 1.0).abs() < 1e-12);
        assert!((sequence_ratio("abc", "") - 0.0).abs() < 1e-12);
    }
}

#[cfg(test)]
mod parity {
    use super::sequence_ratio;

    #[test]
    fn matches_recorded_python() {
        let text = include_str!("../../../tools/parity/reference/difflib/cases.jsonl");
        let mut checked = 0;
        for line in text.lines() {
            let v: serde_json::Value = serde_json::from_str(line).expect("case");
            let (a, b) = (v[0].as_str().expect("a"), v[1].as_str().expect("b"));
            let want = v[2].as_f64().expect("ratio");
            assert_eq!(
                sequence_ratio(a, b).to_bits(),
                want.to_bits(),
                "{a:?} {b:?}"
            );
            checked += 1;
        }
        assert_eq!(checked, 600);
    }
}
