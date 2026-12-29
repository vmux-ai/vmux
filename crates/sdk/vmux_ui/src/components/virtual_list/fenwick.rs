use std::ops::AddAssign;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FenwickSize(pub(super) f64);

impl From<f64> for FenwickSize {
    fn from(value: f64) -> Self {
        if value.is_finite() && value >= 1.0 {
            Self(value)
        } else {
            Self(1.0)
        }
    }
}

impl From<(&FenwickTree, usize)> for FenwickSize {
    fn from((tree, count): (&FenwickTree, usize)) -> Self {
        let mut idx = count.min(tree.values.len());
        let mut sum = 0.0;
        while idx > 0 {
            sum += tree.tree[idx];
            idx &= idx - 1;
        }
        Self(sum)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FenwickTree {
    pub(super) values: Vec<f64>,
    pub(super) tree: Vec<f64>,
}

impl From<Vec<f64>> for FenwickTree {
    fn from(values: Vec<f64>) -> Self {
        let len = values.len();
        let mut tree = vec![0.0; len + 1];
        for (index, &value) in values.iter().enumerate() {
            let slot = index + 1;
            tree[slot] += value;
            let parent = slot + (slot & slot.wrapping_neg());
            if parent <= len {
                tree[parent] += tree[slot];
            }
        }
        Self { values, tree }
    }
}

impl From<(usize, f64)> for FenwickTree {
    fn from((len, fill): (usize, f64)) -> Self {
        Self::from(vec![FenwickSize::from(fill).0; len])
    }
}

impl From<(Vec<f64>, usize, f64)> for FenwickTree {
    fn from((mut values, new_len, fill): (Vec<f64>, usize, f64)) -> Self {
        values.resize(new_len, FenwickSize::from(fill).0);
        Self::from(values)
    }
}

impl From<(usize, f64, &[Option<f64>], &[f64])> for FenwickTree {
    fn from((count, estimated, heights, existing): (usize, f64, &[Option<f64>], &[f64])) -> Self {
        let fallback = FenwickSize::from(estimated).0;
        let mut next = Vec::with_capacity(count + existing.len());
        for index in 0..count {
            let size = heights
                .get(index)
                .copied()
                .flatten()
                .filter(|height| height.is_finite() && *height >= 1.0)
                .unwrap_or(fallback);
            next.push(size);
        }
        next.extend_from_slice(existing);
        Self::from(next)
    }
}

impl TryFrom<(usize, f64, &[Option<f64>])> for FenwickTree {
    type Error = ();

    fn try_from((len, estimated, measured): (usize, f64, &[Option<f64>])) -> Result<Self, ()> {
        let has = len > 0
            && measured
                .iter()
                .take(len)
                .any(|h| h.is_some_and(|v| v.is_finite() && v >= 1.0));
        if !has {
            return Err(());
        }
        Ok(Self::from((len, estimated, measured, &[][..])))
    }
}

impl AddAssign<(usize, f64)> for FenwickTree {
    fn add_assign(&mut self, (index, value): (usize, f64)) {
        let Some(slot) = self.values.get_mut(index) else {
            return;
        };
        let next = FenwickSize::from(value).0;
        let delta = next - *slot;
        if delta.abs() <= f64::EPSILON {
            return;
        }
        *slot = next;
        let len = self.values.len();
        let mut idx = index + 1;
        while idx <= len {
            self.tree[idx] += delta;
            idx += idx & idx.wrapping_neg();
        }
    }
}
