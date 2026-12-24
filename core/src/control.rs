//! The phone as a mouse, a keyboard and a pointer for the computer.
//!
//! All of it goes over one stream, in order: a click has to land where the last move ended. What
//! is still waiting when the link is slow gets added up, so the pointer is late but never lags
//! further and further behind.

use std::sync::Arc;

use tokio::{io::AsyncWriteExt, sync::mpsc};

use crate::{
    carrier::{Incoming, Outgoing},
    node::{Event, Inner, PeerState},
    proto::{Input, InputAction, Move},
    wire,
};

/// More than anyone types at once.
pub(crate) const MAX_TYPED: usize = 16 * 1024;
/// Farther than any screen is wide. Also keeps out what is not a number.
const FAR: f32 = 20_000.0;

/// Open as long as the remote control on the phone is. Dropping it lets go of every key.
pub struct Controller {
    queue: mpsc::UnboundedSender<InputAction>,
}

impl Controller {
    pub(crate) fn new(inner: &Inner, send: Outgoing, recv: Incoming) -> Self {
        let (queue, waiting) = mpsc::unbounded_channel();
        inner.spawn(async move {
            // Kept open, because closing it could stop the other side.
            let _recv = recv;
            if let Err(err) = write(send, waiting).await {
                tracing::debug!("remote control ended: {err:#}");
            }
        });
        Self { queue }
    }

    /// Never waits. `false` when the link is gone.
    pub fn send(&self, action: InputAction) -> bool {
        self.queue.send(action).is_ok()
    }
}

async fn write(
    mut send: Outgoing,
    mut waiting: mpsc::UnboundedReceiver<InputAction>,
) -> anyhow::Result<()> {
    let mut next = None;
    loop {
        let action = match next.take() {
            Some(action) => action,
            None => match waiting.recv().await {
                Some(action) => action,
                None => break,
            },
        };
        let mut action = action;
        while let Ok(newer) = waiting.try_recv() {
            match add(&action, &newer) {
                Some(sum) => action = sum,
                None => {
                    next = Some(newer);
                    break;
                }
            }
        }
        let action = Some(action);
        wire::write(&mut send, &Input { action }).await?;
    }
    send.shutdown().await?;
    Ok(())
}

/// Two in one, when that makes no difference.
fn add(old: &InputAction, new: &InputAction) -> Option<InputAction> {
    let sum = |a: &Move, b: &Move| Move {
        x: a.x + b.x,
        y: a.y + b.y,
    };
    Some(match (old, new) {
        (InputAction::Move(a), InputAction::Move(b)) => InputAction::Move(sum(a, b)),
        (InputAction::Scroll(a), InputAction::Scroll(b)) => InputAction::Scroll(sum(a, b)),
        (InputAction::Point(a), InputAction::Point(b)) => InputAction::Point(sum(a, b)),
        _ => return None,
    })
}

/// Runs on the computer until the phone is done.
pub(crate) async fn receive(inner: &Inner, peer: &Arc<PeerState>, mut recv: Incoming) {
    let id = peer.id;
    loop {
        let input = tokio::select! {
            input = wire::read_patiently::<Input>(&mut recv) => input,
            () = peer.removed.cancelled() => break,
        };
        // Taking the permission back works at once, too.
        if !inner.may_control(id) {
            break;
        }
        match input {
            Ok(Input {
                action: Some(action),
            }) if is_sane(&action) => {
                inner.emit(Event::Input { id, action });
            }
            // From a newer version, or nonsense.
            Ok(_) => {}
            Err(_) => break,
        }
    }
    inner.emit(Event::ControlEnded { id });
}

fn is_sane(action: &InputAction) -> bool {
    match action {
        InputAction::Move(by) | InputAction::Scroll(by) | InputAction::Point(by) => {
            by.x.abs() <= FAR && by.y.abs() <= FAR
        }
        InputAction::Key(key) => (1..=254).contains(&key.code),
        InputAction::Text(typed) => typed.text.len() <= MAX_TYPED && typed.erase <= 4096,
        InputAction::Button(_) | InputAction::PointEnd(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{Key, MouseButton, Press};

    #[test]
    fn adds_up_moves_but_nothing_across_a_click() {
        let go = |x, y| InputAction::Move(Move { x, y });
        assert_eq!(add(&go(1.0, 2.0), &go(0.5, -3.0)), Some(go(1.5, -1.0)));
        let click = InputAction::Button(Press {
            button: MouseButton::Left.into(),
            down: true,
        });
        assert_eq!(add(&go(1.0, 2.0), &click), None);
        assert_eq!(add(&click, &click), None);
        let scroll = InputAction::Scroll(Move { x: 1.0, y: 2.0 });
        assert_eq!(add(&go(1.0, 2.0), &scroll), None);
    }

    #[test]
    fn nonsense_stays_out() {
        let go = |x, y| is_sane(&InputAction::Move(Move { x, y }));
        assert!(go(-300.0, 20.5));
        assert!(!go(f32::NAN, 0.0));
        assert!(!go(0.0, f32::INFINITY));
        let key = |code| is_sane(&InputAction::Key(Key { code, down: true }));
        assert!(key(0x41) && !key(0) && !key(999));
    }
}
