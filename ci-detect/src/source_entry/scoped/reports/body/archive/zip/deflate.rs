//! Match DeflateStream's input boundary. A later malformed block must
//! not replace output already available to a scoped ReadExactly call.
use crate::policy::lean_report::{InflateStep, inflate_step};
use std::io::{self, Read};
use zlib_rs::{Inflate, InflateFlush, Status};

pub(super) const INPUT: usize = 8192;

pub(super) struct Reader<R> {
    input: R,
    state: Inflate,
    data: [u8; INPUT],
    pos: usize,
    end: usize,
    finished: bool,
}

impl<R: Read> Reader<R> {
    pub(super) fn new(input: R) -> Self {
        Self {
            input,
            state: Inflate::new(false, 15),
            data: [0; INPUT],
            pos: 0,
            end: 0,
            finished: false,
        }
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while !out.is_empty() && !self.finished {
            // Drain pending decoder output even if the previous call
            // consumed the entire input window.
            let before = (self.state.total_in(), self.state.total_out());
            let input = &self.data[self.pos..self.end];
            let status = self
                .state
                .decompress(input, out, InflateFlush::NoFlush)
                .map_err(|_| io::ErrorKind::InvalidData)?;
            let consumed = (self.state.total_in() - before.0) as usize;
            let produced = (self.state.total_out() - before.1) as usize;
            self.finished = matches!(status, Status::StreamEnd);
            match inflate_step(self.finished, produced, consumed, input.len()) {
                InflateStep::Reject => return Err(io::ErrorKind::InvalidData.into()),
                InflateStep::Deliver => {
                    self.pos += consumed;
                    return Ok(produced);
                }
                InflateStep::Continue => self.pos += consumed,
                InflateStep::Refill => {
                    self.pos = 0;
                    self.end = self.input.read(&mut self.data)?;
                    if self.end == 0 {
                        return Ok(0);
                    }
                }
            }
        }
        Ok(0)
    }
}
