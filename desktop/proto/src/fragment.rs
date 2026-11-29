//! Splitting frames into GATT values and joining them again.
//!
//! Each value carries one header byte: bit 7 says more pieces follow, bits 0–6 count the
//! pieces from 0. With the MTU iOS and Windows normally agree on (185) every frame fits in
//! one value; the scheme exists for links that stay at the minimum MTU of 23, where a
//! value holds only 20 bytes.

/// Largest frame accepted after joining; the longest real frame is about 90 bytes.
pub const MAX_MESSAGE: usize = 512;
const MORE: u8 = 0x80;

/// Splits `message` into values of at most `limit` bytes each (header included).
pub fn split(message: &[u8], limit: usize) -> Vec<Vec<u8>> {
    let chunk = limit.saturating_sub(1).max(1);
    let pieces: Vec<&[u8]> = if message.is_empty() { vec![&[][..]] } else { message.chunks(chunk).collect() };
    let last = pieces.len() - 1;
    pieces
        .into_iter()
        .enumerate()
        .map(|(i, piece)| {
            let mut value = Vec::with_capacity(piece.len() + 1);
            value.push(if i < last { MORE } else { 0 } | (i as u8 & 0x7f));
            value.extend_from_slice(piece);
            value
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FragmentError {
    Empty,
    /// A piece arrived out of order; the partial frame was dropped.
    OutOfOrder,
    TooLong,
}

/// Joins values from one sender. Out-of-order pieces drop the partial frame instead of
/// guessing, the sender's next frame starts clean with index 0.
#[derive(Default)]
pub struct Reassembler {
    buffer: Vec<u8>,
    next: u8,
}

impl Reassembler {
    pub fn push(&mut self, value: &[u8]) -> Result<Option<Vec<u8>>, FragmentError> {
        let (&head, piece) = value.split_first().ok_or(FragmentError::Empty)?;
        let index = head & 0x7f;
        if index == 0 {
            self.buffer.clear();
            self.next = 0;
        }
        if index != self.next {
            self.buffer.clear();
            self.next = 0;
            return Err(FragmentError::OutOfOrder);
        }
        if self.buffer.len() + piece.len() > MAX_MESSAGE {
            self.buffer.clear();
            self.next = 0;
            return Err(FragmentError::TooLong);
        }
        self.buffer.extend_from_slice(piece);
        if head & MORE != 0 {
            self.next = self.next.wrapping_add(1);
            Ok(None)
        } else {
            self.next = 0;
            Ok(Some(std::mem::take(&mut self.buffer)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_at_minimum_mtu() {
        let message: Vec<u8> = (0..=90).collect();
        let values = split(&message, 20);
        assert!(values.iter().all(|v| v.len() <= 20));
        let mut r = Reassembler::default();
        let mut out = None;
        for v in &values {
            out = r.push(v).unwrap();
        }
        assert_eq!(out.unwrap(), message);
    }

    #[test]
    fn out_of_order_is_dropped_and_next_frame_works() {
        let message: Vec<u8> = (0..50).collect();
        let values = split(&message, 20);
        let mut r = Reassembler::default();
        assert_eq!(r.push(&values[0]).unwrap(), None);
        assert_eq!(r.push(&values[2]), Err(FragmentError::OutOfOrder));
        let single = split(&[1, 2, 3], 20);
        assert_eq!(r.push(&single[0]).unwrap(), Some(vec![1, 2, 3]));
    }
}
