//! One owner per stream. Only a returned Some(Terminal) may be published.
//! The cancel acknowledgement is separate from the terminal event.
use crate::ErrorCode;
use serde::Serialize;

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Cancelling,
    Committing,
    Completed,
    Cancelled,
    Failed,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Terminal {
    Completed {
        #[cfg_attr(test, ts(type = "false"))]
        partial: bool,
    },
    Cancelled {
        #[cfg_attr(test, ts(type = "\"CANCELLED\""))]
        code: ErrorCode,
        partial: bool,
    },
    Failed {
        code: ErrorCode,
        partial: bool,
    },
}

impl Terminal {
    pub fn state(self) -> State {
        match self {
            Self::Completed { .. } => State::Completed,
            Self::Cancelled { .. } => State::Cancelled,
            Self::Failed { .. } => State::Failed,
        }
    }
}

#[derive(Debug, Default)]
pub struct Stream {
    phase: Phase,
    has_content: bool,
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Running,
    Cancelling,
    Committing,
    Finished(Terminal),
}

impl Stream {
    pub fn state(&self) -> State {
        match self.phase {
            Phase::Running => State::Running,
            Phase::Cancelling => State::Cancelling,
            Phase::Committing => State::Committing,
            Phase::Finished(record) => record.state(),
        }
    }

    pub fn terminal(&self) -> Option<Terminal> {
        if let Phase::Finished(record) = self.phase {
            Some(record)
        } else {
            None
        }
    }

    pub fn accept_delta(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.has_content = true;
        true
    }

    pub fn cancel(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.phase = Phase::Cancelling;
        true
    }

    /// Called after the owner has stopped I/O and discarded pending materials.
    pub fn finish_cancel(&mut self) -> Option<Terminal> {
        if self.state() != State::Cancelling {
            return None;
        }
        self.finish(Terminal::Cancelled {
            code: ErrorCode::Cancelled,
            partial: self.has_content,
        })
    }

    pub fn begin_commit(&mut self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        self.phase = Phase::Committing;
        true
    }

    /// Only a successful commit can produce completed.
    pub fn finish_commit(&mut self, result: Result<(), ErrorCode>) -> Option<Terminal> {
        if self.state() != State::Committing {
            return None;
        }
        match result {
            Ok(()) => self.finish(Terminal::Completed { partial: false }),
            Err(code) => self.finish(Terminal::Failed {
                code,
                partial: self.has_content,
            }),
        }
    }

    /// A late transport failure cannot take ownership away from a commit.
    pub fn fail(&mut self, code: ErrorCode) -> Option<Terminal> {
        if code == ErrorCode::Cancelled || self.state() != State::Running {
            return None;
        }
        self.finish(Terminal::Failed {
            code,
            partial: self.has_content,
        })
    }

    fn finish(&mut self, record: Terminal) -> Option<Terminal> {
        self.phase = Phase::Finished(record);
        Some(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_final(mut stream: Stream, record: Terminal) {
        assert!(!stream.accept_delta());
        assert!(!stream.cancel());
        assert!(!stream.begin_commit());
        assert_eq!(stream.finish_commit(Ok(())), None);
        assert_eq!(stream.fail(ErrorCode::Timeout), None);
        assert_eq!(stream.finish_cancel(), None);
        assert_eq!(stream.terminal(), Some(record));
    }

    #[test]
    fn cancellation_wins_before_commit() {
        let mut stream = Stream::default();
        assert!(stream.accept_delta());
        assert!(stream.cancel());
        assert!(!stream.cancel());
        assert_eq!(stream.terminal(), None);
        assert!(!stream.accept_delta());
        assert_eq!(stream.fail(ErrorCode::StreamBroken), None);
        assert!(!stream.begin_commit());
        let record = stream.finish_cancel().unwrap();
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/contracts.json")).unwrap();
        assert_eq!(serde_json::to_value(record).unwrap(), vectors["cancelled"]);
        check_final(stream, record);
    }

    #[test]
    fn commit_wins_but_can_still_fail() {
        for success in [true, false] {
            let mut stream = Stream::default();
            assert_eq!(stream.finish_commit(Ok(())), None);
            assert_eq!(stream.finish_cancel(), None);
            assert!(stream.accept_delta());
            assert!(stream.begin_commit());
            assert!(!stream.cancel());
            assert!(!stream.accept_delta());
            assert_eq!(stream.fail(ErrorCode::StreamBroken), None);
            let result = if success {
                Ok(())
            } else {
                Err(ErrorCode::IoFailed)
            };
            let record = stream.finish_commit(result).unwrap();
            assert_eq!(
                record,
                if success {
                    Terminal::Completed { partial: false }
                } else {
                    Terminal::Failed {
                        code: ErrorCode::IoFailed,
                        partial: true,
                    }
                }
            );
            check_final(stream, record);
        }
    }

    #[test]
    fn early_error_has_no_partial_text() {
        let mut stream = Stream::default();
        let record = stream.fail(ErrorCode::Offline).unwrap();
        assert_eq!(
            record,
            Terminal::Failed {
                code: ErrorCode::Offline,
                partial: false
            }
        );
        check_final(stream, record);
    }
}
