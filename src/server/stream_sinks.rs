//! Where raw pane output goes on its way to a streaming attach client.
//!
//! A normal attach client is fed rendered frames: the server diffs the pane's
//! viewport in the main loop and sends the result. A streaming attach client is
//! fed the pane's own output bytes instead, so the host terminal does the
//! scrolling and keeps the scrollback.
//!
//! Those bytes surface on the pty reader thread (`herdr-pty-<pane>`), which is
//! on the far side of the event channel from the client registry and cannot
//! reach it. Routing them through the main loop would put a per-read allocation
//! and a hop on the hot path of every pane whether anyone is streaming or not.
//! So the sinks live here, the reader writes to them directly, and
//! [`any_connected`] is the cheap question it asks first -- one relaxed atomic
//! load per read, and no copy at all in the overwhelmingly common case where
//! nothing is streaming.
//!
//! Process-wide rather than owned by the server because a process hosts exactly
//! one server, and threading a handle down through pane construction to reach
//! the reader would touch every caller for no behavioural gain.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::sync::OnceLock;

use crate::layout::PaneId;
use crate::protocol::{ServerMessage, TerminalFrame};
use crate::server::client_transport::ClientControlWriter;

/// Number of registered sinks, so the reader can skip the lock entirely.
static SINK_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Frame sequence shared by every stream client. Monotonic is all the field
/// promises, and a stream client never reads it.
static SEQ: AtomicU64 = AtomicU64::new(0);

type SinkTable = Mutex<HashMap<PaneId, Vec<(u64, ClientControlWriter)>>>;

fn sinks() -> &'static SinkTable {
    static SINKS: OnceLock<SinkTable> = OnceLock::new();
    SINKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Whether any client is streaming. False is the common case and costs one
/// relaxed load, which is what keeps this off the pty read path's budget.
pub(crate) fn any_connected() -> bool {
    SINK_COUNT.load(Ordering::Relaxed) > 0
}

/// Start sending `pane_id`'s output to `client_id`.
pub(crate) fn register(pane_id: PaneId, client_id: u64, writer: ClientControlWriter) {
    let mut table = match sinks().lock() {
        Ok(table) => table,
        Err(poisoned) => poisoned.into_inner(),
    };
    let entries = table.entry(pane_id).or_default();
    entries.retain(|(existing, _)| *existing != client_id);
    entries.push((client_id, writer));
    SINK_COUNT.store(table.values().map(Vec::len).sum(), Ordering::Relaxed);
}

/// Stop sending to `client_id`, wherever it was attached.
pub(crate) fn unregister(client_id: u64) {
    let mut table = match sinks().lock() {
        Ok(table) => table,
        Err(poisoned) => poisoned.into_inner(),
    };
    table.retain(|_, entries| {
        entries.retain(|(existing, _)| *existing != client_id);
        !entries.is_empty()
    });
    SINK_COUNT.store(table.values().map(Vec::len).sum(), Ordering::Relaxed);
}

/// Hand one already-framed message to every client streaming `pane_id`.
///
/// The frame is built once by the caller because it is identical for every
/// recipient, and there is almost always exactly one.
pub(crate) fn broadcast(pane_id: PaneId, framed: &[u8]) {
    let table = match sinks().lock() {
        Ok(table) => table,
        Err(poisoned) => poisoned.into_inner(),
    };
    let Some(entries) = table.get(&pane_id) else {
        return;
    };
    for (_, writer) in entries {
        // A send failure here means the client is gone; `unregister` runs from
        // the disconnect path, so there is nothing to clean up from a pty
        // thread that cannot take the server's locks anyway.
        let _ = writer.send(framed.to_vec());
    }
}

/// Frame one read of pane output and hand it to whoever is streaming the pane.
///
/// Called from the pty reader thread, so it does its own framing rather than
/// borrowing the server's helper. Callers must check [`any_connected`] first;
/// this takes the lock unconditionally.
pub(crate) fn forward(pane_id: PaneId, bytes: &[u8]) {
    // `width`, `height` and `full` describe a rendered frame and mean nothing
    // for a byte stream. A stream client writes `bytes` and reads none of the
    // rest, so they carry the pane's output verbatim and nothing else.
    let message = ServerMessage::Terminal(TerminalFrame {
        seq: SEQ.fetch_add(1, Ordering::Relaxed),
        width: 0,
        height: 0,
        full: false,
        bytes: bytes.to_vec(),
    });
    let mut framed = Vec::with_capacity(bytes.len() + 64);
    if let Err(err) = crate::protocol::write_message(&mut framed, &message) {
        // Dropping output silently would desynchronise the client's screen
        // with no way to notice, so say so; the stream is best effort but not
        // quietly lossy.
        tracing::warn!(pane = pane_id.raw(), %err, "failed to frame pane output for a stream client");
        return;
    }
    broadcast(pane_id, &framed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_sinks_means_the_reader_asks_nothing_further() {
        unregister(u64::MAX);
        assert!(!any_connected());
    }

    #[test]
    fn registering_and_dropping_a_sink_tracks_the_count() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (render_tx, _render_rx) = std::sync::mpsc::sync_channel(1);
        let pane = PaneId::from_raw(4242);
        let writer = crate::server::client_transport::ClientWriter::test_channel(tx, render_tx);
        register(pane, 9001, writer.control);
        assert!(any_connected());


        broadcast(pane, b"hello");
        assert_eq!(rx.recv().expect("frame delivered"), b"hello".to_vec());

        // A pane nobody streams is not a delivery.
        broadcast(PaneId::from_raw(4243), b"elsewhere");
        assert!(rx.try_recv().is_err());

        unregister(9001);
        assert!(!any_connected());
    }
}
