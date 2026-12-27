//! What a file holds that someone saved from a flash chip or a drive, or got from a maker. Nothing here talks to a drive.
//! The meanings were taken from VLO's file tools by running them on made-up files.
use crate::{parameter_page, Found};

mod phison_firmware;
mod sandforce_cdu;

/// What the file is and what it says, known by its content. None for any other file. The name plays no part.
pub fn describe(_name: &str, bytes: &[u8]) -> Option<Found> {
    page(bytes).or_else(|| sandforce_cdu::read(bytes)).or_else(|| phison_firmware::read(bytes))
}

/// A flash parameter page, in the ONFI or the JEDEC form, at the start of the file.
fn page(bytes: &[u8]) -> Option<Found> {
    let mut found = Found::default();
    parameter_page::add_all(&mut found, bytes).then_some(found)
}
