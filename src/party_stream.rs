//! Official campaign message-broker transport. Receives events; never publishes game events.
use crate::auth::Session;
use crate::state_context::StateContext;
use serde_json::Value;
use std::{
    collections::VecDeque,
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, stream::MaybeTlsStream};

/// One result, as reported by the campaign broker. A single message can contain several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roll {
    pub private: bool,
    pub who: String,
    pub label: String,
    pub total: i64,
    pub detail: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    Changed(String),
    /// Stable message ID and result position, when supplied.
    Roll(Option<String>, Roll),
    Refresh,
    Closed,
}
pub struct Stream {
    pub rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Stream {
    pub fn start(session: Session, campaign: String, ctx: &StateContext) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        // Test builds have no route to D&D Beyond. A signed-in test has an open stream.
        if cfg!(any(test, feature = "test-support")) {
            let _ = tx.send(Event::Open);
            return Self { rx, cancel };
        }
        let stop = cancel.clone();
        let ctx = ctx.waker();
        thread::spawn(move || {
            let run = (|| -> Result<Event, ()> {
                let addr = ("game-log-api-live.dndbeyond.com", 443)
                    .to_socket_addrs()
                    .map_err(|_| ())?
                    .next()
                    .ok_or(())?;
                let tcp =
                    TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|_| ())?;
                tcp.set_read_timeout(Some(Duration::from_secs(10)))
                    .map_err(|_| ())?;
                tcp.set_write_timeout(Some(Duration::from_secs(10)))
                    .map_err(|_| ())?;
                let config = tungstenite::protocol::WebSocketConfig::default()
                    .max_message_size(Some(256 * 1024))
                    .max_frame_size(Some(256 * 1024));
                let (request, user) =
                    crate::auth::stream_request(&session, &campaign).map_err(|_| ())?;
                let (mut socket, _) =
                    tungstenite::client_tls_with_config(request, tcp, Some(config), None)
                        .map_err(|_| ())?;
                let tcp = match socket.get_mut() {
                    MaybeTlsStream::Plain(s) => s,
                    MaybeTlsStream::Rustls(s) => &mut s.sock,
                    _ => return Err(()),
                };
                tcp.set_read_timeout(Some(Duration::from_secs(1)))
                    .map_err(|_| ())?;
                if stop.load(Ordering::Relaxed) {
                    let _ = socket.close(None);
                    return Ok(Event::Closed);
                }
                tx.send(Event::Open).map_err(|_| ())?;
                ctx.request_repaint();
                let mut heartbeat = Instant::now();
                let mut received = Instant::now();
                let mut seen = VecDeque::new();
                while !stop.load(Ordering::Relaxed) {
                    if session.needs_refresh() {
                        let _ = socket.close(None);
                        return Ok(Event::Refresh);
                    }
                    if heartbeat.elapsed() >= Duration::from_secs(300) {
                        socket
                            .send(Message::Text("{\"data\":\"ping\"}".into()))
                            .map_err(|_| ())?;
                        heartbeat = Instant::now();
                    }
                    if received.elapsed() > Duration::from_secs(345) {
                        break;
                    }
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            received = Instant::now();
                            if text == "pong" {
                                continue;
                            }
                            let events = decode(&text, &campaign, &user, &mut seen);
                            if !events.is_empty() {
                                for event in events {
                                    tx.send(event).map_err(|_| ())?;
                                }
                                ctx.request_repaint();
                            }
                        }
                        Ok(Message::Ping(_)) => {
                            received = Instant::now();
                            socket.flush().map_err(|_| ())?;
                        }
                        Ok(Message::Pong(_)) => received = Instant::now(),
                        Ok(Message::Close(_)) => break,
                        Ok(_) => {}
                        Err(tungstenite::Error::Io(e))
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                    }
                }
                let _ = socket.close(None);
                Ok(Event::Closed)
            })();
            let _ = tx.send(run.unwrap_or(Event::Closed));
            ctx.request_repaint();
        });
        Self { rx, cancel }
    }
}
fn identifier(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}
/// The test stream delivers the same packets as the socket, without a live account.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn events(text: &str, campaign: &str, user: &str) -> Vec<Event> {
    decode(text, campaign, user, &mut VecDeque::new())
}

fn decode(text: &str, campaign: &str, user: &str, seen: &mut VecDeque<String>) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    if identifier(&v["gameId"]).as_deref() != Some(campaign) {
        return vec![];
    }
    if v["eventType"] == "dice/roll/fulfilled" {
        // The history owns roll IDs across socket refreshes. A roll never asks for a sheet.
        return rolls(&v, campaign, user);
    }
    let Some((event, id)) = change(&v) else {
        return vec![];
    };
    if duplicate(seen, event) {
        return vec![];
    }
    vec![Event::Changed(id)]
}

/// Sheet changes and dice have different lifetimes but use the same bounded replay guard.
pub(crate) fn duplicate(seen: &mut VecDeque<String>, id: String) -> bool {
    if seen.contains(&id) {
        return true;
    }
    seen.push_back(id);
    if seen.len() > 256 {
        seen.pop_front();
    }
    false
}

fn change(v: &Value) -> Option<(String, String)> {
    let event = identifier(&v["id"])?;
    if v["eventType"] == "character-sheet/item-shared/fulfilled" {
        return Some((event, "*".into()));
    }
    if v["eventType"] != "character-sheet/character-update/fulfilled" {
        return None;
    }
    let id = identifier(&v["data"]["characterId"])?;
    id.parse::<u64>().ok().filter(|n| *n > 0)?;
    Some((event, id))
}

fn words(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// The envelope and the roll context can both name a recipient. The sender's
/// userId never grants access. Reject a conflicting or incomplete address.
fn rolls(v: &Value, campaign: &str, user: &str) -> Vec<Event> {
    let data = &v["data"];
    let mut private = false;
    for source in [v, &data["context"]] {
        let target = identifier(&source["messageTarget"]);
        match source["messageScope"].as_str() {
            Some("userId") if target.as_deref() == Some(user) => private = true,
            Some("gameId") if target.as_deref() == Some(campaign) => {}
            None if source["messageScope"].is_null() && source["messageTarget"].is_null() => {}
            _ => return vec![],
        }
    }
    let Some(rolls) = data["rolls"].as_array() else {
        return vec![];
    };
    let event = identifier(&v["id"]).filter(|s| !s.trim().is_empty());
    let who = words(&data["context"]["name"]).unwrap_or("Unknown");
    let action = words(&data["action"]);
    rolls
        .iter()
        .enumerate()
        .filter_map(|(index, roll)| {
            let total = roll["result"]["total"].as_i64()?;
            let label = match (action, words(&roll["rollType"])) {
                (Some(a), Some(t)) if !a.eq_ignore_ascii_case(t) => format!("{a} {t}"),
                (Some(a), _) | (_, Some(a)) => a.to_owned(),
                (None, None) => "Roll".to_owned(),
            };
            let id = event.as_ref().map(|id| format!("{id}:{index}"));
            Some(Event::Roll(
                id,
                Roll {
                    private,
                    who: who.to_owned(),
                    label,
                    total,
                    detail: detail(roll, private),
                },
            ))
        })
        .collect()
}

/// The notation lists all the dice. The result's values may contain only those kept.
/// Never deduce advantage from the dice, choose a face, or recompute the total.
fn detail(roll: &Value, private: bool) -> String {
    let mut parts = Vec::new();
    if private {
        parts.push("Private".to_owned());
    }
    if let Some(kind) = words(&roll["rollKind"]) {
        parts.push(kind.to_owned());
    }
    let formula = words(&roll["diceNotationStr"]);
    if let Some(value) = formula {
        // Keep both faces and the modifier. The service names advantage
        // explicitly, so the keep code adds no information for these rolls.
        let shorthand = match words(&roll["rollKind"]) {
            Some("advantage") => Some("2d20kh1"),
            Some("disadvantage") => Some("2d20kl1"),
            _ => None,
        };
        let label = shorthand
            .and_then(|prefix| value.strip_prefix(prefix))
            .filter(|tail| tail.is_empty() || tail.starts_with(['+', '-']))
            .map_or_else(|| value.to_owned(), |tail| format!("2d20{tail}"));
        parts.push(label);
    }
    let notation = &roll["diceNotation"];
    let mut dice = Vec::new();
    for set in notation["set"].as_array().into_iter().flatten() {
        let values: Vec<_> = set["dice"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["dieValue"].as_i64().map(|n| n.to_string()))
            .collect();
        if !values.is_empty() {
            let faces = values.join(", ");
            dice.push(match words(&set["dieType"]) {
                Some(t) if formula.is_none() => format!("{t} ({faces})"),
                _ => faces,
            });
        }
    }
    if dice.is_empty() {
        dice.extend(
            roll["result"]["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_i64().map(|n| n.to_string())),
        );
    }
    if !dice.is_empty() {
        let faces = dice.join(", ");
        parts.push(if formula.is_some() {
            format!("rolled {faces}")
        } else {
            faces
        });
    }
    if formula.is_none()
        && let Some(n) = notation["constant"]
            .as_i64()
            .or_else(|| roll["result"]["constant"].as_i64())
        && n != 0
    {
        parts.push(format!("{n:+}"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_matching_character_updates_trigger_reads() {
        let change = r#"{"id":"a","eventType":"character-sheet/character-update/fulfilled","gameId":"12","data":{"characterId":34}}"#;
        let mut seen = VecDeque::new();
        assert_eq!(
            decode(change, "12", "7", &mut seen),
            [Event::Changed("34".into())]
        );
        assert_eq!(seen, ["a"]);
        assert!(decode(change, "12", "7", &mut seen).is_empty());
        assert!(events(change, "13", "7").is_empty());
        assert!(events(r#"{"id":"a","eventType":"dice/roll/fulfilled","gameId":12,"data":{"characterId":34}}"#,"12","7").is_empty());
        assert_eq!(
            events(
                r#"{"id":"b","eventType":"character-sheet/item-shared/fulfilled","gameId":12}"#,
                "12",
                "7"
            ),
            [Event::Changed("*".into())]
        );
    }

    #[test]
    fn fulfilled_results_keep_their_identity_audience_and_reported_dice() {
        let mut message = json!({
            "id": "a", "eventType": "dice/roll/fulfilled", "gameId": 12,
            "userId": "99", "messageScope": "gameId", "messageTarget": "12",
            "data": {"context": {"name": "Iselle"}, "action": "Perception", "rolls": [
                {"rollType":"check", "rollKind":"advantage",
                 "diceNotation":{"set":[{"dieType":"d20","dice":[{"dieValue":3},{"dieValue":15}]}],"constant":4},
                 "result":{"values":[15],"total":19}},
                {"rollType":"damage", "result":{}},
                {"rollType":"custom type","diceNotationStr":"2d6","result":{"values":[3,2],"total":5}}
            ]}
        });
        let packet = |v: &Value| events(&v.to_string(), "12", "7");
        let expected = [
            Event::Roll(
                Some("a:0".into()),
                Roll {
                    private: false,
                    who: "Iselle".into(),
                    label: "Perception check".into(),
                    total: 19,
                    detail: "advantage · d20 (3, 15) · +4".into(),
                },
            ),
            Event::Roll(
                Some("a:2".into()),
                Roll {
                    private: false,
                    who: "Iselle".into(),
                    label: "Perception custom type".into(),
                    total: 5,
                    detail: "2d6 · rolled 3, 2".into(),
                },
            ),
        ];
        assert_eq!(packet(&message), expected);
        assert!(events(&message.to_string(), "13", "7").is_empty());
        message["data"]["context"]["messageScope"] = json!("userId");
        message["data"]["context"]["messageTarget"] = json!(8);
        assert!(
            packet(&message).is_empty(),
            "context addressed to another account"
        );
        message["data"]["context"]["messageTarget"] = json!(7);
        message["messageScope"] = json!("userId");
        assert!(packet(&message).is_empty());
        message["messageTarget"] = json!(7);
        let mut private = expected;
        for result in &mut private {
            let Event::Roll(_, roll) = result else {
                unreachable!()
            };
            roll.private = true;
            roll.detail.insert_str(0, "Private · ");
        }
        assert_eq!(packet(&message), private);
        message["id"] = Value::Null;
        message["data"]["rolls"][0]["rollKind"] = json!("disadvantage");
        let result = packet(&message);
        let Event::Roll(None, first) = &result[0] else {
            panic!("expected a roll")
        };
        assert_eq!(first.detail, "Private · disadvantage · d20 (3, 15) · +4");
        assert_eq!(first.total, 19);
        message["eventType"] = json!("dice/roll/pending");
        assert!(packet(&message).is_empty());
    }
}
