use std::mem;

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FenwickTree {
    values: Vec<f64>,
    tree: Vec<f64>,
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

impl FenwickTree {
    pub fn filled(len: usize, value: f64) -> Self {
        Self::from(vec![FenwickSize::from(value).0; len])
    }

    pub fn from_sparse(len: usize, estimated: f64, measured: &[Option<f64>]) -> Option<Self> {
        let has = len > 0
            && measured
                .iter()
                .take(len)
                .any(|h| h.is_some_and(|v| v.is_finite() && v >= 1.0));
        has.then(|| Self::from_measured(len, estimated, measured))
    }

    pub fn from_measured(len: usize, estimated: f64, measured: &[Option<f64>]) -> Self {
        let fallback = FenwickSize::from(estimated).0;
        let mut values = Vec::with_capacity(len);
        for index in 0..len {
            let size = measured
                .get(index)
                .copied()
                .flatten()
                .filter(|height| height.is_finite() && *height >= 1.0)
                .unwrap_or(fallback);
            values.push(size);
        }
        Self::from(values)
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<f64> {
        self.values.get(index).copied()
    }

    pub fn total(&self) -> f64 {
        self.prefix_sum(self.values.len())
    }

    pub fn prefix_sum(&self, count: usize) -> f64 {
        let mut idx = count.min(self.values.len());
        let mut sum = 0.0;
        while idx > 0 {
            sum += self.tree[idx];
            idx &= idx - 1;
        }
        sum
    }

    pub fn update(&mut self, index: usize, value: f64) -> f64 {
        let Some(slot) = self.values.get_mut(index) else {
            return 0.0;
        };
        let next = FenwickSize::from(value).0;
        let delta = next - *slot;
        if delta.abs() <= f64::EPSILON {
            return 0.0;
        }
        *slot = next;
        let len = self.values.len();
        let mut idx = index + 1;
        while idx <= len {
            self.tree[idx] += delta;
            idx += idx & idx.wrapping_neg();
        }
        delta
    }

    pub fn find_index(&self, offset: f64) -> usize {
        let len = self.values.len();
        if len == 0 || !offset.is_finite() || offset <= 0.0 {
            return 0;
        }
        let (mut idx, mut acc, mut bit) = (0usize, 0.0_f64, len.next_power_of_two());
        while bit > 0 {
            let next = idx + bit;
            if next <= len && acc + self.tree[next] <= offset {
                acc += self.tree[next];
                idx = next;
            }
            bit >>= 1;
        }
        idx.min(len - 1)
    }

    pub fn resize(&mut self, new_len: usize, fill: f64) {
        let mut values = mem::take(&mut self.values);
        values.resize(new_len, FenwickSize::from(fill).0);
        *self = Self::from(values);
    }

    pub fn prepend(&mut self, count: usize, estimated: f64, heights: &[Option<f64>]) -> f64 {
        if count == 0 {
            return 0.0;
        }
        let mut next = Self::from_measured(count, estimated, heights).values;
        let delta: f64 = next.iter().sum();
        next.extend_from_slice(&self.values);
        *self = Self::from(next);
        delta
    }
}
