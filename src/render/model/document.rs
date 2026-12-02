//! A scene's active Apricot Documents share the same manager list and playback streams.
use crate::assets::{VfxClientRandomState, VfxModelSkinCreationOrder, VfxSharedRandomStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

pub(crate) struct ParticleStreams {
    pub(crate) rng: Arc<VfxSharedRandomStream>,
    pub(crate) aura_order: Arc<VfxModelSkinCreationOrder>,
    active: Mutex<Vec<DocumentIndex>>,
}

impl Default for ParticleStreams {
    fn default() -> Self {
        Self::seeded([123456789, 362436069, 521288629, 88675123])
    }
}

impl ParticleStreams {
    pub(crate) fn seeded(words: [u32; 4]) -> Self {
        Self {
            rng: Arc::new(VfxSharedRandomStream::new(
                VfxClientRandomState::from_words(words),
            )),
            aura_order: Default::default(),
            active: Default::default(),
        }
    }

    pub(crate) fn register(self: &Arc<Self>) -> ActiveDocument {
        let mut list = self.active.lock().unwrap();
        let index = DocumentIndex(Arc::new(AtomicUsize::new(list.len())));
        list.push(index.clone());
        ActiveDocument {
            index,
            streams: self.clone(),
        }
    }
}

/// Uploaded batches observe changes to the index without extending the Document's lifetime.
#[derive(Clone)]
pub(crate) struct DocumentIndex(Arc<AtomicUsize>);

impl DocumentIndex {
    pub(crate) fn get(&self) -> Option<usize> {
        let slot = self.0.load(Ordering::Relaxed);
        (slot != usize::MAX).then_some(slot)
    }
}

pub(crate) struct ActiveDocument {
    pub(crate) index: DocumentIndex,
    streams: Arc<ParticleStreams>,
}

impl Drop for ActiveDocument {
    fn drop(&mut self) {
        let mut list = self.streams.active.lock().unwrap();
        let index = self.index.0.swap(usize::MAX, Ordering::Relaxed);
        // The client fills the vacated slot with the last live Document.
        list.swap_remove(index);
        if let Some(moved) = list.get(index) {
            moved.0.store(index, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_updates_uploaded_document_indices_and_next_registration() {
        let streams = Arc::new(ParticleStreams::default());
        let first = streams.register();
        let second = streams.register();
        let third = streams.register();
        let removed = first.index.clone();
        let moved = third.index.clone();
        drop(first);
        assert_eq!(removed.get(), None);
        assert_eq!(moved.get(), Some(0));
        assert_eq!(second.index.get(), Some(1));
        assert_eq!(streams.register().index.get(), Some(2));
    }
}
