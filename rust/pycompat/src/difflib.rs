//! Python `difflib.SequenceMatcher` (isjunk=None, autojunk=True) and
//! `difflib.get_close_matches`, ported from Lib/difflib.py. Sequences are
//! strings compared per code point, as Python does.

use std::collections::{HashMap, HashSet};

/// `difflib.SequenceMatcher(None, a, b)` over code points.
pub struct SequenceMatcher {
    a: Vec<char>,
    b: Vec<char>,
    b2j: HashMap<char, Vec<usize>>,
    fullbcount: Option<HashMap<char, i64>>,
}

impl SequenceMatcher {
    pub fn new(a: &str, b: &str) -> Self {
        let mut s = SequenceMatcher {
            a: a.chars().collect(),
            b: Vec::new(),
            b2j: HashMap::new(),
            fullbcount: None,
        };
        s.set_seq2(b);
        s
    }

    pub fn set_seq1(&mut self, a: &str) {
        self.a = a.chars().collect();
    }

    pub fn set_seq2(&mut self, b: &str) {
        self.b = b.chars().collect();
        self.fullbcount = None;
        self.chain_b();
    }

    fn chain_b(&mut self) {
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, &elt) in self.b.iter().enumerate() {
            b2j.entry(elt).or_default().push(i);
        }
        let n = self.b.len();
        if n >= 200 {
            let ntest = n / 100 + 1;
            let popular: HashSet<char> = b2j
                .iter()
                .filter(|(_, v)| v.len() > ntest)
                .map(|(k, _)| *k)
                .collect();
            for e in popular {
                b2j.remove(&e);
            }
        }
        self.b2j = b2j;
    }

    /// `find_longest_match(alo, ahi, blo, bhi)` -> (i, j, size)
    pub fn find_longest_match(
        &self,
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let (a, b) = (&self.a, &self.b);
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for (i, ai) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(ai) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j == 0 {
                        0
                    } else {
                        j2len.get(&(j - 1)).copied().unwrap_or(0)
                    } + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        // isbjunk is always false (isjunk=None); popular elements extend here.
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

    /// `get_matching_blocks()` including the final (la, lb, 0) sentinel.
    pub fn get_matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let (la, lb) = (self.a.len(), self.b.len());
        let mut queue = vec![(0, la, 0, lb)];
        let mut blocks = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        blocks.sort();
        let (mut i1, mut j1, mut k1) = (0, 0, 0);
        let mut out = Vec::new();
        for (i2, j2, k2) in blocks {
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 {
                    out.push((i1, j1, k1));
                }
                (i1, j1, k1) = (i2, j2, k2);
            }
        }
        if k1 > 0 {
            out.push((i1, j1, k1));
        }
        out.push((la, lb, 0));
        out
    }

    fn calc(matches: usize, length: usize) -> f64 {
        if length > 0 {
            2.0 * matches as f64 / length as f64
        } else {
            1.0
        }
    }

    pub fn ratio(&self) -> f64 {
        let matches: usize = self.get_matching_blocks().iter().map(|t| t.2).sum();
        Self::calc(matches, self.a.len() + self.b.len())
    }

    pub fn quick_ratio(&mut self) -> f64 {
        if self.fullbcount.is_none() {
            let mut m = HashMap::new();
            for &c in &self.b {
                *m.entry(c).or_insert(0i64) += 1;
            }
            self.fullbcount = Some(m);
        }
        let full = self.fullbcount.as_ref().map(|m| m as &HashMap<char, i64>);
        let mut avail: HashMap<char, i64> = HashMap::new();
        let mut matches = 0;
        for &elt in &self.a {
            let numb = match avail.get(&elt) {
                Some(&n) => n,
                None => full.and_then(|m| m.get(&elt).copied()).unwrap_or(0),
            };
            avail.insert(elt, numb - 1);
            if numb > 0 {
                matches += 1;
            }
        }
        Self::calc(matches, self.a.len() + self.b.len())
    }

    pub fn real_quick_ratio(&self) -> f64 {
        let (la, lb) = (self.a.len(), self.b.len());
        Self::calc(la.min(lb), la + lb)
    }
}

/// `difflib.get_close_matches(word, possibilities, n, cutoff)`.
/// Python raises ValueError for n == 0 or cutoff outside [0, 1]; this returns
/// an empty list in those cases.
pub fn get_close_matches(word: &str, possibilities: &[&str], n: usize, cutoff: f64) -> Vec<String> {
    if n == 0 || !(0.0..=1.0).contains(&cutoff) {
        return Vec::new();
    }
    let mut result: Vec<(f64, &str)> = Vec::new();
    let mut s = SequenceMatcher::new("", word);
    for &x in possibilities {
        s.set_seq1(x);
        if s.real_quick_ratio() >= cutoff && s.quick_ratio() >= cutoff {
            let r = s.ratio();
            if r >= cutoff {
                result.push((r, x));
            }
        }
    }
    // heapq.nlargest(n, result): descending by (score, string)
    result.sort_by(|p, q| q.0.total_cmp(&p.0).then_with(|| q.1.cmp(p.1)));
    result.truncate(n);
    result.into_iter().map(|(_, x)| x.to_string()).collect()
}
