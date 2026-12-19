//! Anonymous standard pipes transferred to the connector at launch.
use super::{PipeInput, PipeOutput};
use std::{fs::File, io, os::windows::io::OwnedHandle};

pub(super) struct Pipes {
    pub(super) input: PipeInput,
    pub(super) output: PipeOutput,
    pub(super) child_input: OwnedHandle,
    pub(super) child_output: OwnedHandle,
}

impl Pipes {
    pub(super) fn open() -> io::Result<Self> {
        let (child_input, input) = win_custody::anonymous_pipe()?;
        let (output, child_output) = win_custody::anonymous_pipe()?;
        Ok(Self {
            input: Box::new(tokio::fs::File::from_std(File::from(input))),
            output: Box::new(tokio::fs::File::from_std(File::from(output))),
            child_input,
            child_output,
        })
    }
}
