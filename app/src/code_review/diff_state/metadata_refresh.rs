#[derive(Default)]
pub(super) struct MetadataRefresh {
    generation: u64,
    running: Option<u64>,
    queued_reload: Option<bool>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Completion {
    Stale,
    Idle,
    Queued(bool),
}

impl MetadataRefresh {
    pub(super) fn request(&mut self, reload: bool) -> Option<u64> {
        if self.running.is_some() {
            self.queued_reload = Some(self.queued_reload.unwrap_or(false) || reload);
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.running = Some(self.generation);
        Some(self.generation)
    }

    pub(super) fn complete(&mut self, generation: u64) -> Completion {
        if self.running != Some(generation) {
            return Completion::Stale;
        }
        self.running = None;
        self.queued_reload
            .take()
            .map_or(Completion::Idle, Completion::Queued)
    }

    pub(super) fn cancel(&mut self) {
        self.running = None;
        self.queued_reload = None;
    }
}

#[cfg(test)]
#[path = "metadata_refresh_tests.rs"]
mod tests;
