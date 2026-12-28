//! Asking the game to delete, rename and cut recordings.
//!
//! The mod API only lists and opens them. GenMC's game (26.4.1-3 and later) also reads
//! `recordings-request.json` in the mod's data folder and answers in `recordings-reply.json`; another
//! game leaves the request lying, and the mod does what it can on its own.

use crate::store::write;
use mod_api::{ClientHost, ConfigPath};
use serde::{Deserialize, Serialize};

const REQUEST: &str = "recordings-request.json";
const REPLY: &str = "recordings-reply.json";
/// Ticks until the game is taken not to answer.
const PATIENCE: u32 = 60;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Want {
    Hello,
    Delete {
        recordings: Vec<String>,
    },
    Rename {
        recording: String,
        name: String,
    },
    Edit {
        recording: String,
        name: String,
        cuts: Vec<(u32, u32)>,
        splits: Vec<u32>,
    },
}

#[derive(Serialize)]
struct Request<'a> {
    id: u64,
    #[serde(flatten)]
    want: &'a Want,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reply {
    id: u64,
    ok: bool,
    error: Option<String>,
    recordings: Vec<String>,
}

#[derive(Default)]
pub struct Mail {
    /// The game answers.
    pub works: bool,
    last: u64,
    waiting: Option<(Want, u32)>,
}

impl Mail {
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Asks for `want`; false when an answer is still awaited or nothing can be written.
    pub fn send(&mut self, host: &dyn ClientHost, want: Want) -> bool {
        if self.busy() {
            return false;
        }
        // An answer of an earlier run must not be taken for this one's.
        if let Ok(path) = ConfigPath::new(REPLY) {
            let _ = host.data_files().delete(&path);
        }
        self.last += 1;
        let request = Request {
            id: self.last,
            want: &want,
        };
        let sent = serde_json::to_vec(&request).is_ok_and(|b| write(host, REQUEST, &b).is_ok());
        if sent {
            self.waiting = Some((want, 0));
        }
        sent
    }

    /// Looks for the answer, once a tick: what was asked, and the recordings it left or a
    /// translation key saying what went wrong.
    pub fn poll(&mut self, host: &dyn ClientHost) -> Option<(Want, Result<Vec<String>, &'static str>)> {
        let (want, ticks) = self.waiting.as_mut()?;
        *ticks += 1;
        let long = matches!(want, Want::Edit { .. });
        if long && *ticks % 10 != 0 {
            return None;
        }
        let late = !long && *ticks > PATIENCE;
        let data = ConfigPath::new(REPLY).ok().and_then(|p| host.data_files().read(&p).ok());
        let answer = match data.and_then(|d| read(&d, self.last)) {
            Some(answer) => answer,
            None if late => Err("genmc_replay.error.unavailable"),
            None => return None,
        };
        let (want, _) = self.waiting.take()?;
        if want == Want::Hello {
            self.works = answer.is_ok();
        }
        Some((want, answer))
    }
}

fn read(data: &[u8], id: u64) -> Option<Result<Vec<String>, &'static str>> {
    let reply: Reply = serde_json::from_slice(data).ok()?;
    (reply.id == id).then(|| {
        if reply.ok {
            return Ok(reply.recordings);
        }
        Err(match reply.error.as_deref() {
            Some("not_found") => "genmc_replay.error.not_found",
            Some("name") => "genmc_replay.error.name",
            Some("exists") => "genmc_replay.error.exists",
            Some("in_use") => "genmc_replay.error.in_use",
            Some("busy") => "genmc_replay.error.busy",
            Some("empty") => "genmc_replay.error.empty",
            _ => "genmc_replay.error.write",
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_answers_are_the_games() {
        let text = |want: &Want| serde_json::to_string(&Request { id: 7, want }).unwrap();
        assert_eq!(text(&Want::Hello), r#"{"id":7,"op":"hello"}"#);
        let edit = Want::Edit {
            recording: "a".into(),
            name: "b".into(),
            cuts: vec![(1, 2)],
            splits: vec![3],
        };
        assert_eq!(
            text(&edit),
            r#"{"id":7,"op":"edit","recording":"a","name":"b","cuts":[[1,2]],"splits":[3]}"#
        );
        let ok = br#"{"id":7,"version":1,"ok":true,"error":null,"recordings":["x"]}"#;
        assert_eq!(read(ok, 7), Some(Ok(vec!["x".into()])));
        assert_eq!(read(ok, 8), None);
        let no = br#"{"id":7,"version":1,"ok":false,"error":"in_use","recordings":[]}"#;
        assert_eq!(read(no, 7), Some(Err("genmc_replay.error.in_use")));
    }
}
