//! (Shared copy of captain-vector-rs's port/pysort.rs.)
//! CPython 3.14's `list.sort` (Objects/listobject.c: count_run, binary insertion,
//! powersort merging with galloping), driven only by a `<` predicate. With a
//! consistent order any stable sort agrees with it; with NaN keys `<` is not a
//! total order and only this exact algorithm reproduces Python's result.

const MIN_GALLOP: usize = 7;
const MAX_MINRUN: usize = 64;

#[derive(Clone, Copy)]
struct Run {
    base: usize,
    len: usize,
    power: i32,
}

struct State<'a, T, F> {
    a: &'a mut [T],
    lt: F,
    min_gallop: usize,
    pending: Vec<Run>,
}

/// `list.sort(reverse=...)` where `lt(x, y)` is `key(x) < key(y)`.
pub fn sort<T: Copy, F: Fn(&T, &T) -> bool>(a: &mut [T], lt: F, reverse: bool) {
    let n = a.len();
    if n < 2 {
        return;
    }
    if reverse {
        a.reverse();
    }
    let mut st = State {
        a,
        lt,
        min_gallop: MIN_GALLOP,
        pending: Vec::new(),
    };
    let minrun = compute_minrun(n);
    let (mut lo, mut remaining) = (0, n);
    while remaining > 0 {
        let mut run = st.count_run(lo, remaining);
        if run < minrun {
            let force = remaining.min(minrun);
            st.binarysort(lo, force, run);
            run = force;
        }
        st.found_new_run(run, n);
        st.pending.push(Run {
            base: lo,
            len: run,
            power: 0,
        });
        lo += run;
        remaining -= run;
    }
    st.force_collapse();
    if reverse {
        st.a.reverse();
    }
}

fn compute_minrun(mut n: usize) -> usize {
    let mut r = 0;
    while n >= MAX_MINRUN {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

fn powerloop(s1: usize, n1: usize, n2: usize, n: usize) -> i32 {
    let mut result = 0;
    let mut a = 2 * s1 + n1;
    let mut b = a + n1 + n2;
    loop {
        result += 1;
        if a >= n {
            a -= n;
            b -= n;
        } else if b >= n {
            break;
        }
        a <<= 1;
        b <<= 1;
    }
    result
}

/// Index in `arr` where `key` goes, left of equal elements (`gallop_left`).
fn gallop_left<T, F: Fn(&T, &T) -> bool>(lt: &F, key: &T, arr: &[T], hint: usize) -> usize {
    let n = arr.len();
    let (mut lastofs, mut ofs): (isize, isize) = (0, 1);
    let h = hint as isize;
    if lt(&arr[hint], key) {
        let maxofs = (n - hint) as isize;
        while ofs < maxofs {
            if lt(&arr[(h + ofs) as usize], key) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        ofs = ofs.min(maxofs);
        lastofs += h;
        ofs += h;
    } else {
        let maxofs = h + 1;
        while ofs < maxofs {
            if lt(&arr[(h - ofs) as usize], key) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        ofs = ofs.min(maxofs);
        let k = lastofs;
        lastofs = h - ofs;
        ofs = h - k;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(&arr[m as usize], key) {
            lastofs = m + 1;
        } else {
            ofs = m;
        }
    }
    ofs as usize
}

/// Index in `arr` where `key` goes, right of equal elements (`gallop_right`).
fn gallop_right<T, F: Fn(&T, &T) -> bool>(lt: &F, key: &T, arr: &[T], hint: usize) -> usize {
    let n = arr.len();
    let (mut lastofs, mut ofs): (isize, isize) = (0, 1);
    let h = hint as isize;
    if lt(key, &arr[hint]) {
        let maxofs = h + 1;
        while ofs < maxofs {
            if lt(key, &arr[(h - ofs) as usize]) {
                lastofs = ofs;
                ofs = (ofs << 1) + 1;
            } else {
                break;
            }
        }
        ofs = ofs.min(maxofs);
        let k = lastofs;
        lastofs = h - ofs;
        ofs = h - k;
    } else {
        let maxofs = (n - hint) as isize;
        while ofs < maxofs {
            if lt(key, &arr[(h + ofs) as usize]) {
                break;
            }
            lastofs = ofs;
            ofs = (ofs << 1) + 1;
        }
        ofs = ofs.min(maxofs);
        lastofs += h;
        ofs += h;
    }
    lastofs += 1;
    while lastofs < ofs {
        let m = lastofs + ((ofs - lastofs) >> 1);
        if lt(key, &arr[m as usize]) {
            ofs = m;
        } else {
            lastofs = m + 1;
        }
    }
    ofs as usize
}

enum End {
    Succeed,
    CopyOther,
}

impl<T: Copy, F: Fn(&T, &T) -> bool> State<'_, T, F> {
    fn binarysort(&mut self, lo: usize, n: usize, ok: usize) {
        let a = &mut self.a[lo..lo + n];
        for ok in ok.max(1)..n {
            let pivot = a[ok];
            let (mut l, mut r) = (0, ok);
            while l < r {
                let m = (l + r) >> 1;
                if (self.lt)(&pivot, &a[m]) {
                    r = m;
                } else {
                    l = m + 1;
                }
            }
            a.copy_within(l..ok, l + 1);
            a[l] = pivot;
        }
    }

    fn count_run(&mut self, lo: usize, remaining: usize) -> usize {
        let lt = &self.lt;
        let a = &mut self.a[lo..lo + remaining];
        let mut n = 1;
        while n < remaining {
            if lt(&a[n], &a[n - 1]) {
                break;
            }
            n += 1;
        }
        if n == remaining {
            return n;
        }
        if n > 1 {
            if lt(&a[0], &a[n - 1]) {
                return n;
            }
            a[..n].reverse();
        }
        n += 1;
        let mut neq = 0;
        let reverse_last_neq = |a: &mut [T], n: usize, neq: &mut usize| {
            if *neq > 0 {
                *neq += 1;
                a[n - *neq..n].reverse();
                *neq = 0;
            }
        };
        while n < remaining {
            if lt(&a[n], &a[n - 1]) {
                reverse_last_neq(a, n, &mut neq);
            } else if lt(&a[n - 1], &a[n]) {
                break;
            } else {
                neq += 1;
            }
            n += 1;
        }
        reverse_last_neq(a, n, &mut neq);
        a[..n].reverse();
        while n < remaining {
            if lt(&a[n], &a[n - 1]) {
                break;
            }
            n += 1;
        }
        n
    }

    fn found_new_run(&mut self, n2: usize, listlen: usize) {
        let Some(top) = self.pending.last().copied() else {
            return;
        };
        let power = powerloop(top.base, top.len, n2, listlen);
        while self.pending.len() > 1 && self.pending[self.pending.len() - 2].power > power {
            self.merge_at(self.pending.len() - 2);
        }
        if let Some(last) = self.pending.last_mut() {
            last.power = power;
        }
    }

    fn force_collapse(&mut self) {
        while self.pending.len() > 1 {
            let p = &self.pending;
            let mut n = p.len() - 2;
            if n > 0 && p[n - 1].len < p[n + 1].len {
                n -= 1;
            }
            self.merge_at(n);
        }
    }

    fn merge_at(&mut self, i: usize) {
        let (mut sa, mut na) = (self.pending[i].base, self.pending[i].len);
        let (sb, nb) = (self.pending[i + 1].base, self.pending[i + 1].len);
        self.pending[i].len = na + nb;
        if i + 3 == self.pending.len() {
            self.pending[i + 1] = self.pending[i + 2];
        }
        self.pending.pop();
        let k = gallop_right(&self.lt, &self.a[sb], &self.a[sa..sa + na], 0);
        sa += k;
        na -= k;
        if na == 0 {
            return;
        }
        let nb = gallop_left(&self.lt, &self.a[sa + na - 1], &self.a[sb..sb + nb], nb - 1);
        if nb == 0 {
            return;
        }
        if na <= nb {
            self.merge_lo(sa, na, sb, nb);
        } else {
            self.merge_hi(sa, na, sb, nb);
        }
    }

    fn merge_lo(&mut self, sa: usize, mut na: usize, sb: usize, mut nb: usize) {
        let tmp: Vec<T> = self.a[sa..sa + na].to_vec();
        let (mut dest, mut pa, mut pb) = (sa, 0usize, sb);
        let a = &mut *self.a;
        let lt = &self.lt;
        a[dest] = a[pb];
        dest += 1;
        pb += 1;
        nb -= 1;
        let end = 'merge: {
            if nb == 0 {
                break 'merge End::Succeed;
            }
            if na == 1 {
                break 'merge End::CopyOther;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut acount, mut bcount) = (0usize, 0usize);
                loop {
                    if lt(&a[pb], &tmp[pa]) {
                        a[dest] = a[pb];
                        dest += 1;
                        pb += 1;
                        bcount += 1;
                        acount = 0;
                        nb -= 1;
                        if nb == 0 {
                            break 'merge End::Succeed;
                        }
                        if bcount >= min_gallop {
                            break;
                        }
                    } else {
                        a[dest] = tmp[pa];
                        dest += 1;
                        pa += 1;
                        acount += 1;
                        bcount = 0;
                        na -= 1;
                        if na == 1 {
                            break 'merge End::CopyOther;
                        }
                        if acount >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                loop {
                    min_gallop -= usize::from(min_gallop > 1);
                    self.min_gallop = min_gallop;
                    let k = gallop_right(lt, &a[pb], &tmp[pa..pa + na], 0);
                    acount = k;
                    if k > 0 {
                        a[dest..dest + k].copy_from_slice(&tmp[pa..pa + k]);
                        dest += k;
                        pa += k;
                        na -= k;
                        if na == 1 {
                            break 'merge End::CopyOther;
                        }
                        if na == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    a[dest] = a[pb];
                    dest += 1;
                    pb += 1;
                    nb -= 1;
                    if nb == 0 {
                        break 'merge End::Succeed;
                    }
                    let k = gallop_left(lt, &tmp[pa], &a[pb..pb + nb], 0);
                    bcount = k;
                    if k > 0 {
                        a.copy_within(pb..pb + k, dest);
                        dest += k;
                        pb += k;
                        nb -= k;
                        if nb == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    a[dest] = tmp[pa];
                    dest += 1;
                    pa += 1;
                    na -= 1;
                    if na == 1 {
                        break 'merge End::CopyOther;
                    }
                    if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                        break;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::Succeed => a[dest..dest + na].copy_from_slice(&tmp[pa..pa + na]),
            End::CopyOther => {
                a.copy_within(pb..pb + nb, dest);
                a[dest + nb] = tmp[pa];
            }
        }
    }

    fn merge_hi(&mut self, sa: usize, mut na: usize, sb: usize, mut nb: usize) {
        let tmp: Vec<T> = self.a[sb..sb + nb].to_vec();
        let basea = sa;
        let a = &mut *self.a;
        let lt = &self.lt;
        // Indices can step one below their base: keep them signed.
        let mut dest = (sb + nb - 1) as isize;
        let mut pa = (sa + na - 1) as isize;
        let mut pb = nb as isize - 1;
        let at = |i: isize| i as usize;
        a[at(dest)] = a[at(pa)];
        dest -= 1;
        pa -= 1;
        na -= 1;
        let end = 'merge: {
            if na == 0 {
                break 'merge End::Succeed;
            }
            if nb == 1 {
                break 'merge End::CopyOther;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let (mut acount, mut bcount) = (0usize, 0usize);
                loop {
                    if lt(&tmp[at(pb)], &a[at(pa)]) {
                        a[at(dest)] = a[at(pa)];
                        dest -= 1;
                        pa -= 1;
                        acount += 1;
                        bcount = 0;
                        na -= 1;
                        if na == 0 {
                            break 'merge End::Succeed;
                        }
                        if acount >= min_gallop {
                            break;
                        }
                    } else {
                        a[at(dest)] = tmp[at(pb)];
                        dest -= 1;
                        pb -= 1;
                        bcount += 1;
                        acount = 0;
                        nb -= 1;
                        if nb == 1 {
                            break 'merge End::CopyOther;
                        }
                        if bcount >= min_gallop {
                            break;
                        }
                    }
                }
                min_gallop += 1;
                loop {
                    min_gallop -= usize::from(min_gallop > 1);
                    self.min_gallop = min_gallop;
                    let k = na - gallop_right(lt, &tmp[at(pb)], &a[basea..basea + na], na - 1);
                    acount = k;
                    if k > 0 {
                        dest -= k as isize;
                        pa -= k as isize;
                        a.copy_within(at(pa + 1)..at(pa + 1) + k, at(dest + 1));
                        na -= k;
                        if na == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    a[at(dest)] = tmp[at(pb)];
                    dest -= 1;
                    pb -= 1;
                    nb -= 1;
                    if nb == 1 {
                        break 'merge End::CopyOther;
                    }
                    let k = nb - gallop_left(lt, &a[at(pa)], &tmp[..nb], nb - 1);
                    bcount = k;
                    if k > 0 {
                        dest -= k as isize;
                        pb -= k as isize;
                        a[at(dest + 1)..at(dest + 1) + k]
                            .copy_from_slice(&tmp[at(pb + 1)..at(pb + 1) + k]);
                        nb -= k;
                        if nb == 1 {
                            break 'merge End::CopyOther;
                        }
                        if nb == 0 {
                            break 'merge End::Succeed;
                        }
                    }
                    a[at(dest)] = a[at(pa)];
                    dest -= 1;
                    pa -= 1;
                    na -= 1;
                    if na == 0 {
                        break 'merge End::Succeed;
                    }
                    if !(acount >= MIN_GALLOP || bcount >= MIN_GALLOP) {
                        break;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match end {
            End::Succeed => {
                if nb > 0 {
                    let start = at(dest - (nb as isize - 1));
                    a[start..start + nb].copy_from_slice(&tmp[..nb]);
                }
            }
            End::CopyOther => {
                let from = at(pa + 1 - na as isize);
                let to = at(dest + 1 - na as isize);
                a.copy_within(from..from + na, to);
                dest -= na as isize;
                a[at(dest)] = tmp[at(pb)];
            }
        }
    }
}

/// `sorted(xs)` where `<` may raise (TypeError between unorderable types): the error of
/// the first comparison that raises, in the order CPython's algorithm makes them.
pub fn try_sorted<T: Clone, F: Fn(&T, &T) -> Result<bool, String>>(
    xs: &[T],
    lt: F,
) -> Result<Vec<T>, String> {
    let err: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let mut idx: Vec<usize> = (0..xs.len()).collect();
    sort(
        &mut idx,
        |&a, &b| {
            if err.borrow().is_some() {
                return false;
            }
            match lt(&xs[a], &xs[b]) {
                Ok(r) => r,
                Err(e) => {
                    *err.borrow_mut() = Some(e);
                    false
                }
            }
        },
        false,
    );
    match err.into_inner() {
        Some(e) => Err(e),
        None => Ok(idx.into_iter().map(|i| xs[i].clone()).collect()),
    }
}

/// `sorted(xs)` for floats with Python's `<`.
pub fn sorted_floats(xs: &[f64], reverse: bool) -> Vec<f64> {
    let mut v = xs.to_vec();
    sort(&mut v, |a, b| a < b, reverse);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_and_is_stable() {
        let mut v: Vec<(i64, usize)> = (0..1000).map(|i| ((i * 7919) % 13, i as usize)).collect();
        sort(&mut v, |a, b| a.0 < b.0, false);
        assert!(
            v.windows(2)
                .all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1))
        );
        let mut r: Vec<(i64, usize)> = (0..300).map(|i| ((i * 31) % 17, i as usize)).collect();
        sort(&mut r, |a, b| a.0 < b.0, true);
        assert!(
            r.windows(2)
                .all(|w| w[0].0 > w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1))
        );
    }
}
