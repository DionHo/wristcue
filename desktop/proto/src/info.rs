//! The info characteristic: what a watch reads right after connecting, to recognise a
//! paired PC (by its id, since Windows changes its Bluetooth address) and to see whether
//! the PC is ready to pair.

use crate::frame::FrameError;
use crate::{PcId, MAX_NAME, VERSION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcInfo {
    pub pairing_open: bool,
    /// The PC writes a debug log and wants the watch's diagnostics lines (`Command::Log`).
    /// Older watches ignore the flag.
    pub diagnostics: bool,
    pub pc_id: PcId,
    pub name: String,
}

const PAIRING_OPEN: u8 = 0x01;
const DIAGNOSTICS: u8 = 0x02;

impl PcInfo {
    pub fn encode(&self) -> Vec<u8> {
        let name = crate::clip_name(&self.name);
        let flags = if self.pairing_open { PAIRING_OPEN } else { 0 } | if self.diagnostics { DIAGNOSTICS } else { 0 };
        let mut out = vec![VERSION, flags];
        out.extend_from_slice(&self.pc_id);
        out.push(name.len() as u8);
        out.extend_from_slice(name.as_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<PcInfo, FrameError> {
        match bytes {
            [] => Err(FrameError::Empty),
            [version, ..] if *version != VERSION => Err(FrameError::Version(*version)),
            [_, flags, rest @ ..] if rest.len() >= 9 => {
                let pc_id: PcId = rest[..8].try_into().unwrap();
                let len = rest[8] as usize;
                if len > MAX_NAME {
                    return Err(FrameError::Name);
                }
                let name = rest.get(9..9 + len).ok_or(FrameError::Length)?;
                Ok(PcInfo {
                    pairing_open: flags & PAIRING_OPEN != 0,
                    diagnostics: flags & DIAGNOSTICS != 0,
                    pc_id,
                    name: String::from_utf8_lossy(name).into_owned(),
                })
            }
            _ => Err(FrameError::Length),
        }
    }
}
