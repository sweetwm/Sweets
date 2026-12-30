use std::ops::{Deref, DerefMut};

/// a value whose revision moves on every mutable access, so an unchanged
/// revision proves an unchanged value. Never wrap interior mutability
pub(crate) struct Tracked<T> {
    value: T,
    revision: u64,
}

impl<T> Tracked<T> {
    pub(crate) fn new(value: T) -> Self {
        Self { value, revision: 0 }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.revision = self.revision.wrapping_add(1);
        &mut self.value
    }
}

#[cfg(test)]
mod tests {
    use super::Tracked;

    #[test]
    fn only_mutable_access_moves_the_revision() {
        let mut list = Tracked::new(vec![1]);
        assert_eq!(list.len(), 1);
        assert_eq!(list.revision(), 0);
        list.push(2);
        assert_eq!(list.revision(), 1);
        list.retain(|_| true);
        assert_eq!(list.revision(), 2);
    }
}
