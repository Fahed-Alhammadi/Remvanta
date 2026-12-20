//! The other computer's screen, on its way from the core to a session window. The core
//! hands over each decoded picture; this packs it and gives it to the page, which draws it.
//!
//! A packed picture is: width and height as little-endian u32, then the Y, U and V planes
//! (I420) with no padding at the end of a row.
//!
//! The page says when it has drawn a picture. Until then a newer one waits here, and an
//! even newer one replaces it: a slow page skips pictures, it never falls behind.

use std::collections::HashMap;
use std::sync::Mutex;

use remvanta_engine::Frame;
use tauri::ipc::{Channel, InvokeResponseBody};

/// Packs one picture. Rows may be wider in memory than the picture (the stride).
pub fn pack(frame: &Frame) -> Vec<u8> {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    let planes = [
        (frame.y, frame.stride_y as usize, width, height),
        (frame.u, frame.stride_u as usize, half_width, half_height),
        (frame.v, frame.stride_v as usize, half_width, half_height),
    ];
    let mut out = Vec::with_capacity(8 + width * height + 2 * half_width * half_height);
    out.extend_from_slice(&frame.width.to_le_bytes());
    out.extend_from_slice(&frame.height.to_le_bytes());
    for (data, stride, columns, rows) in planes {
        for row in 0..rows {
            let Some(line) = data.get(row * stride..row * stride + columns) else { return Vec::new() };
            out.extend_from_slice(line);
        }
    }
    out
}

/// One page's turn-taking: at most one picture is on its way at a time.
#[derive(Default)]
pub struct Gate {
    busy: bool,
    waiting: Option<Vec<u8>>,
}

impl Gate {
    /// A new picture. Returns it if the page is free to take it now.
    pub fn offer(&mut self, picture: Vec<u8>) -> Option<Vec<u8>> {
        if self.busy {
            self.waiting = Some(picture);
            return None;
        }
        self.busy = true;
        Some(picture)
    }

    /// The page has drawn. Returns the picture that waited, if one did.
    pub fn drawn(&mut self) -> Option<Vec<u8>> {
        let next = self.waiting.take();
        self.busy = next.is_some();
        next
    }
}

struct Sink {
    channel: Channel<InvokeResponseBody>,
    gate: Gate,
}

/// The session windows that are listening, by session id.
#[derive(Default)]
pub struct Frames {
    sinks: Mutex<HashMap<String, Sink>>,
}

impl Frames {
    /// Called by the core for every picture of every session.
    pub fn take(&self, session_id: &str, frame: &Frame) {
        let Ok(mut sinks) = self.sinks.lock() else { return };
        let Some(sink) = sinks.get_mut(session_id) else { return };
        let packed = pack(frame);
        if packed.is_empty() {
            return;
        }
        if let Some(picture) = sink.gate.offer(packed)
            && sink.channel.send(InvokeResponseBody::Raw(picture)).is_err()
        {
            sinks.remove(session_id);
        }
    }
}

impl Frames {
    pub fn close(&self, session_id: &str) {
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.remove(session_id);
        }
    }
}

/// A session window starts listening. A second call for the same session replaces the first
/// (the page was loaded again).
#[tauri::command]
pub fn frames_open(frames: tauri::State<'_, Frames>, session_id: String, channel: Channel<InvokeResponseBody>) {
    if let Ok(mut sinks) = frames.sinks.lock() {
        sinks.insert(session_id, Sink { channel, gate: Gate::default() });
    }
}

/// The page has drawn the picture it was given.
#[tauri::command]
pub fn frames_drawn(frames: tauri::State<'_, Frames>, session_id: String) {
    let Ok(mut sinks) = frames.sinks.lock() else { return };
    let Some(sink) = sinks.get_mut(&session_id) else { return };
    if let Some(picture) = sink.gate.drawn()
        && sink.channel.send(InvokeResponseBody::Raw(picture)).is_err()
    {
        sinks.remove(&session_id);
    }
}

#[tauri::command]
pub fn frames_close(frames: tauri::State<'_, Frames>, session_id: String) {
    frames.close(&session_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_packed_without_the_padding_of_its_rows() {
        // 4 x 2, with rows of 6 bytes in memory for Y and 3 for U and V.
        let y = [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0];
        let u = [9, 10, 0];
        let v = [11, 12, 0];
        let packed = pack(&Frame { width: 4, height: 2, y: &y, u: &u, v: &v, stride_y: 6, stride_u: 3, stride_v: 3 });
        assert_eq!(packed, [4, 0, 0, 0, 2, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    }

    #[test]
    fn an_odd_size_keeps_the_half_pixels() {
        // 3 x 3: the colour planes are 2 x 2.
        let y = [1; 9];
        let u = [2; 4];
        let v = [3; 4];
        let packed = pack(&Frame { width: 3, height: 3, y: &y, u: &u, v: &v, stride_y: 3, stride_u: 2, stride_v: 2 });
        assert_eq!(packed.len(), 8 + 9 + 4 + 4);
        assert_eq!(&packed[17..], [2, 2, 2, 2, 3, 3, 3, 3]);
    }

    #[test]
    fn a_picture_with_too_little_data_is_not_sent() {
        let short = [0u8; 4];
        assert!(pack(&Frame { width: 4, height: 2, y: &short, u: &short, v: &short, stride_y: 4, stride_u: 2, stride_v: 2 }).is_empty());
    }

    #[test]
    fn a_free_page_gets_the_picture_at_once() {
        let mut gate = Gate::default();
        assert_eq!(gate.offer(vec![1]), Some(vec![1]));
    }

    #[test]
    fn a_busy_page_gets_only_the_newest_picture_when_it_is_free_again() {
        let mut gate = Gate::default();
        gate.offer(vec![1]);
        assert_eq!(gate.offer(vec![2]), None);
        assert_eq!(gate.offer(vec![3]), None);
        assert_eq!(gate.drawn(), Some(vec![3]));
        assert_eq!(gate.offer(vec![4]), None, "the page is drawing 3");
        assert_eq!(gate.drawn(), Some(vec![4]));
        assert_eq!(gate.drawn(), None);
        assert_eq!(gate.offer(vec![5]), Some(vec![5]));
    }
}
