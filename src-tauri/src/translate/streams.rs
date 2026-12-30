use super::{ErrorCode, StreamControl, valid_agent_id};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) const PAGE_BLOCK_CONCURRENCY: usize = 6;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StreamKey {
    pub request_id: String,
    pub epoch: u32,
    pub stream_id: String,
}

enum Phase {
    CancelPending,
    Active(StreamControl, bool),
    Finished,
}

// One lock arbitrates registration, early cancellation and completion. Keep
// tombstones for the live epoch so late cancels cannot poison a reused ID.
#[derive(Default)]
pub(crate) struct Streams {
    epoch: u32,
    entries: BTreeMap<StreamKey, Phase>,
}

impl Streams {
    fn active_collision(&self, key: &StreamKey) -> bool {
        self.entries.iter().any(|(other, phase)| {
            matches!(phase, Phase::Active(..))
                && (other.stream_id == key.stream_id || other.request_id == key.request_id)
        })
    }

    fn check(&mut self, key: &StreamKey, current: u32) -> Result<(), ErrorCode> {
        if !valid_agent_id(&key.request_id) || !valid_agent_id(&key.stream_id) {
            return Err(ErrorCode::BadInput);
        }
        if key.epoch != current || current < self.epoch {
            return Err(ErrorCode::StaleHandle);
        }
        if current > self.epoch {
            for phase in self.entries.values() {
                if let Phase::Active(control, _) = phase {
                    control.cancel();
                }
            }
            self.entries.clear();
            self.epoch = current;
        }
        Ok(())
    }

    pub fn register(&mut self, key: &StreamKey, current: u32) -> Result<StreamControl, ErrorCode> {
        self.admit(key, current, false)
    }

    pub fn admit(
        &mut self,
        key: &StreamKey,
        current: u32,
        page_block: bool,
    ) -> Result<StreamControl, ErrorCode> {
        self.check(key, current)?;
        if page_block
            && self
                .entries
                .values()
                .filter(
                    |phase| matches!(phase,Phase::Active(control,true) if !control.is_cancelled()),
                )
                .count()
                >= PAGE_BLOCK_CONCURRENCY
        {
            return Err(ErrorCode::Busy);
        }
        let control = StreamControl::new();
        match self.entries.get(key) {
            Some(Phase::CancelPending) => control.cancel(),
            Some(_) => return Err(ErrorCode::Conflict),
            None => {}
        }
        if self.active_collision(key) {
            return Err(ErrorCode::Conflict);
        }
        self.entries
            .insert(key.clone(), Phase::Active(control.clone(), page_block));
        Ok(control)
    }

    pub fn cancel(&mut self, key: StreamKey, current: u32) -> Result<bool, ErrorCode> {
        self.check(&key, current)?;
        match self.entries.get(&key) {
            Some(Phase::Active(control, _)) => control.cancel(),
            Some(_) => return Ok(false),
            None => {
                if self.active_collision(&key) {
                    return Ok(false);
                }
                if self
                    .entries
                    .values()
                    .filter(|phase| matches!(phase, Phase::CancelPending))
                    .count()
                    >= 256
                {
                    return Err(ErrorCode::Limit);
                }
                self.entries.insert(key, Phase::CancelPending);
            }
        }
        Ok(true)
    }

    pub fn finish(&mut self, key: &StreamKey) {
        if let Some(phase @ Phase::Active(..)) = self.entries.get_mut(key) {
            *phase = Phase::Finished;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(request: &str, epoch: u32) -> StreamKey {
        StreamKey {
            request_id: request.into(),
            stream_id: "shared".into(),
            epoch,
        }
    }

    #[test]
    fn six_page_slots_leave_selection_available_and_release_on_cancel() {
        let mut streams = Streams::default();
        let id = |name: &str| StreamKey {
            request_id: name.into(),
            stream_id: name.into(),
            epoch: 5,
        };
        let controls: Vec<_> = (0..PAGE_BLOCK_CONCURRENCY)
            .map(|i| streams.admit(&id(&format!("page-{i}")), 5, true).unwrap())
            .collect();
        assert!(matches!(
            streams.admit(&id("page-extra"), 5, true),
            Err(ErrorCode::Busy)
        ));
        let selection = streams.register(&id("selection"), 5).unwrap();
        streams.cancel(id("page-0"), 5).unwrap();
        assert!(
            controls[0].is_cancelled()
                && controls[1..].iter().all(|c| !c.is_cancelled())
                && !selection.is_cancelled()
        );
        assert!(streams.admit(&id("page-extra"), 5, true).is_ok());
    }

    #[test]
    fn only_the_exact_triple_cancels_and_completed_keys_cannot_replay() {
        let mut streams = Streams::default();
        let first = key("first", 5);
        let next = key("next", 5);
        let active = streams.register(&first, 5).unwrap();
        assert!(!streams.cancel(next.clone(), 5).unwrap());
        assert!(
            !streams
                .cancel(
                    StreamKey {
                        stream_id: "other".into(),
                        ..first.clone()
                    },
                    5
                )
                .unwrap()
        );
        assert_eq!(
            streams.cancel(key("first", 4), 5),
            Err(ErrorCode::StaleHandle)
        );
        assert!(matches!(
            streams.register(&next, 5),
            Err(ErrorCode::Conflict)
        ));
        assert!(!active.is_cancelled());
        assert!(streams.cancel(first.clone(), 5).unwrap());
        assert!(active.is_cancelled());
        streams.finish(&first);
        assert!(matches!(
            streams.register(&first, 5),
            Err(ErrorCode::Conflict)
        ));
        let active = streams.register(&next, 5).unwrap();
        assert!(!streams.cancel(first, 5).unwrap());
        assert!(!active.is_cancelled());
        let current = streams.register(&key("next", 6), 6).unwrap();
        assert!(active.is_cancelled());
        streams.finish(&next);
        assert_eq!(streams.cancel(next, 6), Err(ErrorCode::StaleHandle));
        assert!(!current.is_cancelled());
    }

    #[test]
    fn early_cancel_does_not_leak_to_a_reused_stream_or_next_epoch() {
        let mut streams = Streams::default();
        let early = key("early", 3);
        assert!(streams.cancel(early.clone(), 3).unwrap());
        let other = key("other", 3);
        assert!(!streams.register(&other, 3).unwrap().is_cancelled());
        streams.finish(&other);
        assert!(streams.register(&early, 3).unwrap().is_cancelled());
        streams.finish(&early);
        let reused = key("reused", 3);
        assert!(streams.cancel(reused.clone(), 3).unwrap());
        assert!(!streams.cancel(other, 3).unwrap());
        assert!(streams.register(&reused, 3).unwrap().is_cancelled());
        assert!(
            !streams
                .register(&key("early", 4), 4)
                .unwrap()
                .is_cancelled()
        );
        assert!(matches!(
            streams.register(&early, 4),
            Err(ErrorCode::StaleHandle)
        ));
    }
}
