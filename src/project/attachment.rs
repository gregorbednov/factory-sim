//! External files carried alongside the process model.
use std::{path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(try_from = "StoredAttachment")]
pub struct Attachment {
    pub filename: String,
    #[serde(with = "attachment_bytes")]
    pub bytes: Arc<[u8]>,
    #[serde(skip)]
    digest: [u8; 32],
}

impl PartialEq for Attachment {
    fn eq(&self, other: &Self) -> bool {
        self.filename == other.filename && self.digest == other.digest && self.bytes == other.bytes
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAttachment {
    filename: String,
    #[serde(with = "attachment_bytes")]
    bytes: Arc<[u8]>,
}

impl TryFrom<StoredAttachment> for Attachment {
    type Error = anyhow::Error;

    fn try_from(saved: StoredAttachment) -> Result<Self> {
        Self::from_bytes(saved.filename, saved.bytes)
    }
}

impl Attachment {
    pub fn new(filename: String, bytes: Vec<u8>) -> Result<Self> {
        Self::from_bytes(filename, bytes.into())
    }

    fn from_bytes(filename: String, bytes: Arc<[u8]>) -> Result<Self> {
        let attachment = Self {
            filename,
            digest: Sha256::digest(&bytes).into(),
            bytes,
        };
        attachment.validate()?;
        Ok(attachment)
    }

    pub fn sha256(&self) -> String {
        format!("{:x}", sha2::digest::Output::<Sha256>::from(self.digest))
    }

    pub fn extension(&self) -> String {
        Path::new(&self.filename)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            !self.filename.is_empty()
                && self.filename.trim() == self.filename
                && self.filename.chars().count() <= 180
                && !self.filename.chars().any(char::is_control)
                && !self.filename.contains(['/', '\\']),
            "invalid attachment filename"
        );
        ensure!(
            !self.bytes.is_empty() && self.bytes.len() <= MAX_ATTACHMENT_BYTES,
            "an automation attachment must contain between 1 byte and 20 MiB"
        );
        let extension = self.extension();
        ensure!(
            matches!(
                extension.as_str(),
                "pdf"
                    | "dwg"
                    | "dxf"
                    | "xlsx"
                    | "docx"
                    | "ods"
                    | "odt"
                    | "csv"
                    | "txt"
                    | "sig"
                    | "p7s"
            ),
            "unsupported automation attachment format {extension}"
        );
        ensure!(
            extension != "pdf" || self.bytes.starts_with(b"%PDF-"),
            "invalid PDF attachment header"
        );
        Ok(())
    }
}

mod attachment_bytes {
    use super::*;
    use serde::{Deserializer, Serializer, de};

    pub fn serialize<S: Serializer>(bytes: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<[u8]>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode_attachment(&text)
            .map(Arc::from)
            .map_err(de::Error::custom)
    }
}

pub(super) fn decode_attachment(text: &str) -> Result<Vec<u8>> {
    ensure!(
        text.len() <= MAX_ATTACHMENT_BYTES.div_ceil(3) * 4,
        "automation attachment exceeds 20 MiB"
    );
    let bytes = STANDARD
        .decode(text)
        .context("invalid automation attachment encoding")?;
    ensure!(
        bytes.len() <= MAX_ATTACHMENT_BYTES,
        "automation attachment exceeds 20 MiB"
    );
    Ok(bytes)
}
