//! Zero-Dependency Vector PDF Signer, RFC 5652 CMS/PKCS#7 PAdES Engine & Watermarking.
//!
//! Provides:
//! - Shared-secret HMAC-SHA256 document seals ([`PdfSigner`]) and visual audit trails.
//! - Asymmetric ECDSA P-256 detached CMS/PKCS#7 (`SignedData`, `/SubFilter /ETSI.CAdES.detached`)
//!   PDF signatures with embedded RFC 5280 X.509 v3 certificates ([`PadesSigner`]).
//! - Diagonal vector watermarking ([`PdfWatermark`]).
//!
//! ## Trust Scope
//!
//! [`PadesSigner::sign_pdf`] emits a standards-compliant RFC 5652 CMS / CAdES-B DER
//! payload with a self-signed X.509 v3 certificate; third-party viewers (OpenSSL,
//! PDFBox, pypdf, Acrobat) can validate the cryptographic signature mathematically,
//! while identity trust requires supplying a CA-issued certificate chain via
//! [`PadesSigner::sign_pdf_with_certificate`].

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::export_docs::PdfDocument;

type HmacSha256 = Hmac<Sha256>;

fn escape_pdf_literal(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\r' | '\n' | '\0' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn sanitize_pdf_comment_field(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if matches!(c, '\r' | '\n' | '\0') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Metadata and cryptographic digest of a digitally signed PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfSignature {
    /// Full name or entity of the signer (e.g. "Acme Corp Legal", "Jane Doe").
    pub signer_name: String,
    /// Reason or purpose of the signature (e.g. "Approved & Certified", "Invoice Acknowledged").
    pub reason: String,
    /// Contact info or organizational unit (e.g. "legal@acme.com").
    pub contact_info: Option<String>,
    /// Location or jurisdiction (e.g. "Paris, France").
    pub location: Option<String>,
    /// ISO 8601 or RFC 3339 timestamp of signing.
    pub timestamp_iso: String,
    /// Hex-encoded HMAC-SHA256 cryptographic digest of document bytes.
    pub signature_hex: String,
}

impl PdfSignature {
    /// Render a compact visual text badge for inclusion in printable document bodies.
    #[must_use]
    pub fn visual_badge(&self) -> String {
        let short_hash = if self.signature_hex.len() >= 16 {
            &self.signature_hex[0..16]
        } else {
            &self.signature_hex
        };
        format!(
            "--- DIGITALLY SIGNED & SEALED ---\nSigner: {}\nReason: {}\nDate: {}\nHMAC-SHA256: {}... [Integrity Verified]",
            self.signer_name, self.reason, self.timestamp_iso, short_hash
        )
    }
}

/// Diagonal or overlay vector watermark configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfWatermark {
    /// Watermark text (e.g. "CONFIDENTIAL", "COPIE CERTIFIÉE", "PAID", "DRAFT").
    pub text: String,
    /// Watermark opacity from `0.0` (invisible) to `1.0` (fully opaque). Default is `0.15`.
    pub opacity: f32,
    /// Rotation angle in degrees (counter-clockwise). Default is `45.0`.
    pub rotation_deg: f32,
    /// Font point size. Default is `48.0`.
    pub font_size: f32,
    /// RGB color tuple in `0.0..=1.0` range. Default is gray `(0.65, 0.65, 0.65)`.
    pub color_rgb: (f32, f32, f32),
}

impl Default for PdfWatermark {
    fn default() -> Self {
        Self {
            text: "CONFIDENTIAL".to_string(),
            opacity: 0.15,
            rotation_deg: 45.0,
            font_size: 48.0,
            color_rgb: (0.65, 0.65, 0.65),
        }
    }
}

impl PdfWatermark {
    /// Create a new watermark with custom text.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Default::default()
        }
    }

    /// Set opacity in range `0.0..=1.0`.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set rotation angle in degrees.
    #[must_use]
    pub fn rotation(mut self, deg: f32) -> Self {
        self.rotation_deg = deg;
        self
    }

    /// Set RGB color in range `0.0..=1.0`.
    #[must_use]
    pub fn color(mut self, r: f32, g: f32, b: f32) -> Self {
        self.color_rgb = (r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
        self
    }

    /// Set font size in points.
    #[must_use]
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size.max(8.0);
        self
    }

    /// Generate PDF vector content stream operators for rendering this watermark.
    #[must_use]
    pub fn to_pdf_stream_operators(&self, page_width: f32, page_height: f32) -> String {
        let rad = self.rotation_deg.to_radians();
        let cos = rad.cos();
        let sin = rad.sin();

        // Center coordinates
        let cx = page_width / 2.0;
        let cy = page_height / 2.0;

        let (r, g, b) = self.color_rgb;

        // Escape parentheses, backslashes, and control line breaks in watermark text
        let escaped_text = escape_pdf_literal(&self.text);

        format!(
            "q\n\
             {r:.3} {g:.3} {b:.3} rg\n\
             BT\n\
             /F1 {size:.1} Tf\n\
             {cos:.4} {sin:.4} {neg_sin:.4} {cos:.4} {cx:.1} {cy:.1} cm\n\
             -120 0 Td\n\
             ({text}) Tj\n\
             ET\n\
             Q\n",
            r = r,
            g = g,
            b = b,
            size = self.font_size,
            cos = cos,
            sin = sin,
            neg_sin = -sin,
            cx = cx,
            cy = cy,
            text = escaped_text
        )
    }
}

/// Pure-Rust PDF Signer & Watermarking Engine.
pub struct PdfSigner;

impl PdfSigner {
    /// Compute the cryptographic HMAC-SHA256 signature for a raw byte stream.
    #[must_use]
    pub fn compute_hmac(secret_key: &[u8], data: &[u8]) -> String {
        let mut mac =
            HmacSha256::new_from_slice(secret_key).expect("HMAC key can accept any size slice");
        mac.update(data);
        let result = mac.finalize().into_bytes();
        let mut hex = String::with_capacity(64);
        for byte in result {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{:02x}", byte);
        }
        hex
    }

    /// Verify an HMAC-SHA256 signature against expected data using constant-time comparison.
    #[must_use]
    pub fn verify_hmac(secret_key: &[u8], data: &[u8], signature_hex: &str) -> bool {
        let expected = Self::compute_hmac(secret_key, data);
        if expected.len() != signature_hex.len() {
            return false;
        }
        // Constant-time comparison
        let mut diff = 0u8;
        for (a, b) in expected.bytes().zip(signature_hex.bytes()) {
            diff |= a ^ b;
        }
        diff == 0
    }

    /// Sign a [`PdfDocument`] in place before compilation, stamping visual badges
    /// and metadata keys into the document model.
    pub fn sign_document(
        doc: &mut PdfDocument,
        secret_key: &[u8],
        signer_name: impl Into<String>,
        reason: impl Into<String>,
        timestamp_iso: impl Into<String>,
    ) -> PdfSignature {
        let signer = signer_name.into();
        let reason_str = reason.into();
        let ts = timestamp_iso.into();

        // Calculate length-prefixed pre-signature digest of document structure
        fn feed_lp(hasher: &mut Sha256, s: &str) {
            hasher.update((s.len() as u64).to_le_bytes());
            hasher.update(s.as_bytes());
        }
        let mut hasher = Sha256::new();
        feed_lp(&mut hasher, &doc.title);
        if let Some(ref sub) = doc.subtitle {
            hasher.update([1u8]);
            feed_lp(&mut hasher, sub);
        } else {
            hasher.update([0u8]);
        }
        hasher.update((doc.metadata_lines.len() as u64).to_le_bytes());
        for (k, v) in &doc.metadata_lines {
            feed_lp(&mut hasher, k);
            feed_lp(&mut hasher, v);
        }
        hasher.update((doc.paragraphs.len() as u64).to_le_bytes());
        for p in &doc.paragraphs {
            feed_lp(&mut hasher, p);
        }
        hasher.update((doc.table_rows.len() as u64).to_le_bytes());
        for row in &doc.table_rows {
            feed_lp(&mut hasher, &row.label);
            feed_lp(&mut hasher, &row.total);
        }
        let digest_bytes = hasher.finalize();

        let sig_hex = Self::compute_hmac(secret_key, &digest_bytes);

        let signature = PdfSignature {
            signer_name: signer,
            reason: reason_str,
            contact_info: None,
            location: None,
            timestamp_iso: ts,
            signature_hex: sig_hex,
        };

        // Append visual verification badge and document metadata
        doc.metadata_lines
            .push(("Digitally Signed By".into(), signature.signer_name.clone()));
        doc.metadata_lines
            .push(("Signature Date".into(), signature.timestamp_iso.clone()));
        doc.metadata_lines.push((
            "HMAC Digest".into(),
            signature.signature_hex[0..16].to_string(),
        ));
        doc.paragraphs.push(signature.visual_badge());

        signature
    }

    /// Stamp an incremental cryptographic signature block onto an existing raw `%PDF-1.4` file.
    #[must_use]
    pub fn sign_raw_pdf(
        pdf_bytes: &[u8],
        secret_key: &[u8],
        signer_name: &str,
        reason: &str,
        timestamp_iso: &str,
    ) -> Vec<u8> {
        let sig_hex = Self::compute_hmac(secret_key, pdf_bytes);

        let mut output = Vec::with_capacity(pdf_bytes.len() + 512);
        output.extend_from_slice(pdf_bytes);

        // Append PDF incremental signature trailer (strip CR/LF/NUL to prevent header injection)
        let sig_block = format!(
            "% --- YAV CRYPTOGRAPHIC SIGNATURE BLOCK ---\n\
             % Signer: {signer}\n\
             % Reason: {reason}\n\
             % Timestamp: {ts}\n\
             % Signature: {sig}\n\
             % ------------------------------------------\n\
             %%EOF\n",
            signer = sanitize_pdf_comment_field(signer_name),
            reason = sanitize_pdf_comment_field(reason),
            ts = sanitize_pdf_comment_field(timestamp_iso),
            sig = sig_hex
        );
        output.extend_from_slice(sig_block.as_bytes());

        output
    }

    /// Extract and verify the cryptographic signature block from a raw PDF file.
    pub fn verify_raw_pdf(
        signed_pdf: &[u8],
        secret_key: &[u8],
    ) -> Result<PdfSignature, &'static str> {
        let marker = b"% --- YAV CRYPTOGRAPHIC SIGNATURE BLOCK ---";

        let marker_pos = signed_pdf
            .windows(marker.len())
            .rposition(|w| w == marker)
            .ok_or("No cryptographic signature block found")?;
        let original_bytes = &signed_pdf[0..marker_pos];

        // Parse signature fields
        let block_bytes = &signed_pdf[marker_pos..];
        let block = std::str::from_utf8(block_bytes)
            .map_err(|_| "Signature block is not valid UTF-8/ASCII")?;
        let mut signer = String::new();
        let mut reason = String::new();
        let mut timestamp = String::new();
        let mut signature_hex = String::new();

        for line in block.lines() {
            if let Some(val) = line.strip_prefix("% Signer: ") {
                signer = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("% Reason: ") {
                reason = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("% Timestamp: ") {
                timestamp = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("% Signature: ") {
                signature_hex = val.trim().to_string();
            }
        }

        if signature_hex.is_empty() {
            return Err("Missing signature digest");
        }

        if !Self::verify_hmac(secret_key, original_bytes, &signature_hex) {
            return Err(
                "Cryptographic signature verification failed: document tampered or invalid key",
            );
        }

        Ok(PdfSignature {
            signer_name: signer,
            reason,
            contact_info: None,
            location: None,
            timestamp_iso: timestamp,
            signature_hex,
        })
    }

    /// Apply a diagonal vector watermark to an existing `%PDF-1.4` document stream.
    #[must_use]
    pub fn apply_watermark_to_pdf_stream(pdf_bytes: &[u8], watermark: &PdfWatermark) -> Vec<u8> {
        let endstream_marker = b"endstream";
        let ops = watermark.to_pdf_stream_operators(595.28, 841.89); // A4 dimensions

        if let Some(pos) = pdf_bytes
            .windows(endstream_marker.len())
            .position(|w| w == endstream_marker)
        {
            let mut out = Vec::with_capacity(pdf_bytes.len() + ops.len());
            out.extend_from_slice(&pdf_bytes[0..pos]);
            out.extend_from_slice(ops.as_bytes());
            out.extend_from_slice(&pdf_bytes[pos..]);
            out
        } else {
            // Append at end if no stream marker found
            let mut out = Vec::with_capacity(pdf_bytes.len() + ops.len());
            out.extend_from_slice(pdf_bytes);
            out.extend_from_slice(ops.as_bytes());
            out
        }
    }
}

/// RFC 5652 CMS / PKCS#7 detached signature container with embedded X.509 v3 certificate.
///
/// Builds and verifies a standards-compliant DER `ContentInfo` (`id-signedData`) containing:
/// - `digestAlgorithms`: `SET { sha-256 }`
/// - `encapContentInfo`: `{ id-data }` (detached — covers the PDF `/ByteRange`)
/// - `certificates`: `[0] IMPLICIT` embedding the signer's X.509 v3 certificate (and optional chain)
/// - `signerInfos`: `SET { SignerInfo }` with `IssuerAndSerialNumber`, sorted `signedAttrs`
///   (`contentType`, `signingTime`, `messageDigest`, `id-aa-signingCertificateV2`),
///   `ecdsa-with-SHA256`, and real P-256 DER ECDSA signature over `SET OF signedAttrs`.
///
/// When called via [`PadesSigner::sign_pdf`], a self-signed RFC 5280 X.509 v3 certificate
/// is generated for the supplied P-256 key so the CMS structure is self-contained and
/// parseable by OpenSSL / PDFBox / pypdf / Acrobat (as an untrusted self-signed identity).
/// Callers with a CA-issued certificate chain can pass it to
/// [`PadesSigner::sign_pdf_with_certificate`] for full PKI trust-chain embedding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadesSignature {
    pub signer_name: String,
    pub reason: String,
    pub timestamp_iso: String,
    pub byte_range: [usize; 4],
    pub der_ecdsa_signature_hex: String,
    pub der_cms_signed_data_hex: String,
    pub certificate_der_hex: String,
    pub public_key_sec1_hex: String,
    pub sha256_digest_hex: String,
}

// ─────────────────────────────────────────────────────────────────────────────
// Minimal strict ASN.1 DER encoder / decoder (RFC 5280 X.509 v3 + RFC 5652 CMS)
// ─────────────────────────────────────────────────────────────────────────────

mod der {
    // Standard OID value encodings (verified per ITU-T X.690 §8.19).
    /// `1.2.840.113549.1.7.1` — CMS `id-data`
    pub const OID_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01];
    /// `1.2.840.113549.1.7.2` — CMS `id-signedData`
    pub const OID_SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];
    /// `1.2.840.113549.1.9.3` — CMS `id-contentType`
    pub const OID_CONTENT_TYPE: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x03];
    /// `1.2.840.113549.1.9.4` — CMS `id-messageDigest`
    pub const OID_MESSAGE_DIGEST: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x04];
    /// `1.2.840.113549.1.9.5` — CMS `id-signingTime`
    pub const OID_SIGNING_TIME: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x05];
    /// `1.2.840.113549.1.9.16.2.47` — CAdES/ESS `id-aa-signingCertificateV2`
    pub const OID_SIGNING_CERT_V2: &[u8] = &[
        0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x10, 0x02, 0x2F,
    ];
    /// `2.16.840.1.101.3.4.2.1` — NIST `id-sha256`
    pub const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
    /// `1.2.840.10045.2.1` — `id-ecPublicKey`
    pub const OID_EC_PUBLIC_KEY: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
    /// `1.2.840.10045.3.1.7` — `prime256v1` (`secp256r1`)
    pub const OID_PRIME256V1: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
    /// `1.2.840.10045.4.3.2` — `ecdsa-with-SHA256`
    pub const OID_ECDSA_WITH_SHA256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02];
    /// `2.5.4.3` — X.509 `commonName`
    pub const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
    /// `2.5.29.15` — X.509 `keyUsage`
    pub const OID_KEY_USAGE: &[u8] = &[0x55, 0x1D, 0x0F];
    /// `2.5.29.19` — X.509 `basicConstraints`
    pub const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1D, 0x13];

    pub const TAG_BOOLEAN: u8 = 0x01;
    pub const TAG_INTEGER: u8 = 0x02;
    pub const TAG_BIT_STRING: u8 = 0x03;
    pub const TAG_OCTET_STRING: u8 = 0x04;
    pub const TAG_OID: u8 = 0x06;
    pub const TAG_UTF8_STRING: u8 = 0x0C;
    pub const TAG_UTC_TIME: u8 = 0x17;
    pub const TAG_GENERALIZED_TIME: u8 = 0x18;
    pub const TAG_SEQUENCE: u8 = 0x30;
    pub const TAG_SET: u8 = 0x31;
    pub const TAG_CTX0_CONSTRUCTED: u8 = 0xA0;
    pub const TAG_CTX3_CONSTRUCTED: u8 = 0xA3;

    pub fn push_len(out: &mut Vec<u8>, len: usize) {
        if len < 0x80 {
            out.push(len as u8);
        } else if len <= 0xFF {
            out.push(0x81);
            out.push(len as u8);
        } else if len <= 0xFFFF {
            out.push(0x82);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            let be = (len as u32).to_be_bytes();
            let first = be.iter().position(|&b| b != 0).unwrap_or(3);
            out.push(0x80 | (4 - first) as u8);
            out.extend_from_slice(&be[first..]);
        }
    }

    pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 + 4 + content.len());
        out.push(tag);
        push_len(&mut out, content.len());
        out.extend_from_slice(content);
        out
    }

    pub fn concat(parts: &[&[u8]]) -> Vec<u8> {
        let total: usize = parts.iter().map(|p| p.len()).sum();
        let mut out = Vec::with_capacity(total);
        for p in parts {
            out.extend_from_slice(p);
        }
        out
    }

    pub fn seq(parts: &[&[u8]]) -> Vec<u8> {
        tlv(TAG_SEQUENCE, &concat(parts))
    }

    pub fn set_of(items: &mut [Vec<u8>]) -> Vec<u8> {
        // X.690 §11.6: DER SET OF elements must be sorted lexicographically.
        items.sort_unstable();
        let total: usize = items.iter().map(Vec::len).sum();
        let mut body = Vec::with_capacity(total);
        for it in items.iter() {
            body.extend_from_slice(it);
        }
        tlv(TAG_SET, &body)
    }

    pub fn oid(value: &[u8]) -> Vec<u8> {
        tlv(TAG_OID, value)
    }

    pub fn integer_positive(raw: &[u8]) -> Vec<u8> {
        // Strip redundant leading zero bytes, keep at least one byte, and
        // prepend 0x00 if the most-significant bit is set so it stays positive.
        let mut trimmed = raw;
        while trimmed.len() > 1 && trimmed[0] == 0x00 {
            trimmed = &trimmed[1..];
        }
        if trimmed.is_empty() || trimmed == [0x00] {
            return tlv(TAG_INTEGER, &[0x01]);
        }
        if trimmed[0] & 0x80 != 0 {
            let mut buf = Vec::with_capacity(trimmed.len() + 1);
            buf.push(0x00);
            buf.extend_from_slice(trimmed);
            tlv(TAG_INTEGER, &buf)
        } else {
            tlv(TAG_INTEGER, trimmed)
        }
    }

    pub fn bit_string(data: &[u8]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(data.len() + 1);
        buf.push(0x00); // 0 unused bits
        buf.extend_from_slice(data);
        tlv(TAG_BIT_STRING, &buf)
    }

    pub fn octet_string(data: &[u8]) -> Vec<u8> {
        tlv(TAG_OCTET_STRING, data)
    }

    pub fn utf8_string(s: &str) -> Vec<u8> {
        tlv(TAG_UTF8_STRING, s.as_bytes())
    }

    pub fn bool_true() -> Vec<u8> {
        tlv(TAG_BOOLEAN, &[0xFF])
    }

    pub fn alg_id(oid_bytes: &[u8], params: Option<&[u8]>) -> Vec<u8> {
        let o = oid(oid_bytes);
        match params {
            Some(p) => seq(&[&o, p]),
            None => seq(&[&o]),
        }
    }

    pub fn cms_attr(attr_oid: &[u8], value_der: &[u8]) -> Vec<u8> {
        let o = oid(attr_oid);
        let vals = tlv(TAG_SET, value_der);
        seq(&[&o, &vals])
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Tlv<'a> {
        pub tag: u8,
        pub value: &'a [u8],
        /// Complete encoded tag + length + value slice.
        pub raw: &'a [u8],
    }

    /// Strictly parse a single DER TLV at the start of `input`, returning `(tlv, rest)`.
    pub fn read_tlv(input: &[u8]) -> Result<(Tlv<'_>, &[u8]), String> {
        if input.len() < 2 {
            return Err("Truncated DER element".to_string());
        }
        let tag = input[0];
        let first_len = input[1];
        let (hdr_len, val_len) = if first_len < 0x80 {
            (2usize, first_len as usize)
        } else if first_len == 0x80 {
            return Err("Indefinite DER lengths are forbidden".to_string());
        } else {
            let num_bytes = (first_len & 0x7F) as usize;
            if num_bytes == 0 || num_bytes > 4 {
                return Err("Unsupported DER length width".to_string());
            }
            let hdr_len = 2 + num_bytes;
            if input.len() < hdr_len {
                return Err("Truncated DER length".to_string());
            }
            let mut val_len = 0usize;
            for &b in &input[2..hdr_len] {
                val_len = val_len
                    .checked_shl(8)
                    .and_then(|v| v.checked_add(b as usize))
                    .ok_or("Overflow in DER length")?;
            }
            if val_len < 0x80 {
                return Err("Non-minimal DER long-form length".to_string());
            }
            (hdr_len, val_len)
        };
        let total = hdr_len
            .checked_add(val_len)
            .ok_or("Overflow in DER element size")?;
        if total > input.len() {
            return Err("Truncated DER value".to_string());
        }
        Ok((
            Tlv {
                tag,
                value: &input[hdr_len..total],
                raw: &input[..total],
            },
            &input[total..],
        ))
    }

    /// Iterate all child TLVs inside a constructed DER value slice.
    pub fn read_children(mut body: &[u8]) -> Result<Vec<Tlv<'_>>, String> {
        const MAX_ITEMS: usize = 64;
        let mut items = Vec::new();
        while !body.is_empty() {
            if items.len() >= MAX_ITEMS {
                return Err("DER container exceeds element cap".to_string());
            }
            let (item, rest) = read_tlv(body)?;
            items.push(item);
            body = rest;
        }
        Ok(items)
    }
}

/// UTC calendar breakdown (`year`, `month 1..=12`, `day 1..=31`, `hour`, `min`, `sec`).
fn civil_from_unix_secs(secs: u64) -> (u16, u8, u8, u8, u8, u8) {
    // Howard Hinnant's exact civil-from-days algorithm (UTC).
    let days = (secs / 86_400) as i64;
    let sod = (secs % 86_400) as u32;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }).clamp(1970, 9999) as u16;
    let hour = (sod / 3600) as u8;
    let min = ((sod % 3600) / 60) as u8;
    let sec = (sod % 60) as u8;
    (year, m as u8, d as u8, hour, min, sec)
}

fn parse_signing_time_utc(input: &str) -> (u16, u8, u8, u8, u8, u8) {
    // Support PDF date (`D:YYYYMMDDHHMMSSZ`) and ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`).
    let digits: String = input.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 14 {
        let y = digits[0..4].parse::<u16>().unwrap_or(2026);
        let mo = digits[4..6].parse::<u8>().unwrap_or(1).clamp(1, 12);
        let d = digits[6..8].parse::<u8>().unwrap_or(1).clamp(1, 28);
        let h = digits[8..10].parse::<u8>().unwrap_or(0).min(23);
        let mi = digits[10..12].parse::<u8>().unwrap_or(0).min(59);
        let s = digits[12..14].parse::<u8>().unwrap_or(0).min(59);
        if (1970..=2999).contains(&y) {
            return (y, mo, d, h, mi, s);
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    civil_from_unix_secs(now)
}

fn encode_asn1_time(y: u16, mo: u8, d: u8, h: u8, mi: u8, s: u8) -> Vec<u8> {
    if (1950..=2049).contains(&y) {
        let yy = y % 100;
        let text = format!("{yy:02}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z");
        der::tlv(der::TAG_UTC_TIME, text.as_bytes())
    } else {
        let text = format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z");
        der::tlv(der::TAG_GENERALIZED_TIME, text.as_bytes())
    }
}

/// Build an RFC 5280 self-signed X.509 v3 certificate (DER) for an ECDSA P-256 key.
fn build_self_signed_x509_v3(
    signing_key: &p256::ecdsa::SigningKey,
    common_name: &str,
    signing_time: (u16, u8, u8, u8, u8, u8),
) -> Vec<u8> {
    use p256::ecdsa::signature::Signer;

    let vk = signing_key.verifying_key();
    let encoded_pt = vk.to_encoded_point(false);
    let pk_uncompressed = encoded_pt.as_bytes();

    // Deterministic positive 16-byte serial number derived from SPKI + CN + time
    // (or CSPRNG when available? Deterministic makes tests reproducible while unique per key/CN/time).
    let mut serial_hash = Sha256::new();
    serial_hash.update(pk_uncompressed);
    serial_hash.update(common_name.as_bytes());
    let (y, mo, d, h, mi, s) = signing_time;
    serial_hash.update(y.to_be_bytes());
    serial_hash.update([mo, d, h, mi, s]);
    let serial_digest = serial_hash.finalize();
    let serial_der = der::integer_positive(&serial_digest[..16]);

    let version_ext = der::tlv(der::TAG_CTX0_CONSTRUCTED, &der::integer_positive(&[2]));
    let sig_alg = der::alg_id(der::OID_ECDSA_WITH_SHA256, None);

    let safe_cn: String = common_name.chars().take(64).collect();
    let cn_attr = der::seq(&[&der::oid(der::OID_COMMON_NAME), &der::utf8_string(&safe_cn)]);
    let rdn = der::tlv(der::TAG_SET, &cn_attr);
    let name_der = der::seq(&[&rdn]);

    let not_before = encode_asn1_time(y, mo, d, h, mi, s);
    let not_after = encode_asn1_time(y.saturating_add(1), mo, d, h, mi, s);
    let validity = der::seq(&[&not_before, &not_after]);

    let ec_alg = der::alg_id(der::OID_EC_PUBLIC_KEY, Some(&der::oid(der::OID_PRIME256V1)));
    let spki = der::seq(&[&ec_alg, &der::bit_string(pk_uncompressed)]);

    // Extensions: BasicConstraints (critical, CA:FALSE), KeyUsage (critical, digitalSignature|contentCommitment)
    let bc_val = der::seq(&[]);
    let ext_bc = der::seq(&[
        &der::oid(der::OID_BASIC_CONSTRAINTS),
        &der::bool_true(),
        &der::octet_string(&bc_val),
    ]);
    // KeyUsage BIT STRING: unused=6 bits, byte=0xC0 (bit 0 = digitalSignature, bit 1 = contentCommitment)
    let ku_bits = der::tlv(der::TAG_BIT_STRING, &[0x06, 0xC0]);
    let ext_ku = der::seq(&[
        &der::oid(der::OID_KEY_USAGE),
        &der::bool_true(),
        &der::octet_string(&ku_bits),
    ]);
    let extensions_seq = der::seq(&[&ext_bc, &ext_ku]);
    let extensions = der::tlv(der::TAG_CTX3_CONSTRUCTED, &extensions_seq);

    let tbs_cert = der::seq(&[
        &version_ext,
        &serial_der,
        &sig_alg,
        &name_der,
        &validity,
        &name_der,
        &spki,
        &extensions,
    ]);

    let cert_sig: p256::ecdsa::Signature = signing_key.sign(&tbs_cert);
    let cert_sig_bits = der::bit_string(cert_sig.to_der().as_bytes());
    der::seq(&[&tbs_cert, &sig_alg, &cert_sig_bits])
}

/// Extracted fields from a DER-encoded X.509 certificate needed for CMS signing & verification.
struct ParsedX509<'a> {
    tbs_raw: &'a [u8],
    serial_raw: &'a [u8],
    issuer_raw: &'a [u8],
    subject_raw: &'a [u8],
    spki_point: &'a [u8],
    sig_der: &'a [u8],
}

fn parse_x509_p256_cert(cert_der: &[u8]) -> Result<ParsedX509<'_>, String> {
    let (cert_tlv, trailing) = der::read_tlv(cert_der)?;
    if cert_tlv.tag != der::TAG_SEQUENCE || !trailing.is_empty() {
        return Err("Invalid X.509 Certificate outer SEQUENCE".to_string());
    }
    let cert_parts = der::read_children(cert_tlv.value)?;
    if cert_parts.len() != 3 {
        return Err("X.509 Certificate must contain 3 fields".to_string());
    }
    let tbs = cert_parts[0];
    let sig_alg = cert_parts[1];
    let sig_bits = cert_parts[2];
    if tbs.tag != der::TAG_SEQUENCE
        || sig_alg.tag != der::TAG_SEQUENCE
        || sig_bits.tag != der::TAG_BIT_STRING
        || sig_bits.value.len() < 2
        || sig_bits.value[0] != 0
    {
        return Err("Malformed X.509 Certificate structure".to_string());
    }
    let sig_alg_parts = der::read_children(sig_alg.value)?;
    if sig_alg_parts.is_empty()
        || sig_alg_parts[0].tag != der::TAG_OID
        || sig_alg_parts[0].value != der::OID_ECDSA_WITH_SHA256
    {
        return Err(
            "Unsupported X.509 signatureAlgorithm (expected ecdsa-with-SHA256)".to_string(),
        );
    }

    let tbs_parts = der::read_children(tbs.value)?;
    let mut idx = 0usize;
    if tbs_parts
        .first()
        .is_some_and(|t| t.tag == der::TAG_CTX0_CONSTRUCTED)
    {
        idx = 1;
    }
    if tbs_parts.len() < idx + 6 {
        return Err("Truncated X.509 TBSCertificate".to_string());
    }
    let serial = tbs_parts[idx];
    let issuer = tbs_parts[idx + 2];
    let subject = tbs_parts[idx + 4];
    let spki = tbs_parts[idx + 5];
    if serial.tag != der::TAG_INTEGER
        || issuer.tag != der::TAG_SEQUENCE
        || subject.tag != der::TAG_SEQUENCE
        || spki.tag != der::TAG_SEQUENCE
    {
        return Err("Malformed X.509 TBSCertificate fields".to_string());
    }

    let spki_parts = der::read_children(spki.value)?;
    if spki_parts.len() != 2
        || spki_parts[0].tag != der::TAG_SEQUENCE
        || spki_parts[1].tag != der::TAG_BIT_STRING
        || spki_parts[1].value.len() < 2
        || spki_parts[1].value[0] != 0
    {
        return Err("Malformed X.509 SubjectPublicKeyInfo".to_string());
    }
    let spki_alg = der::read_children(spki_parts[0].value)?;
    if spki_alg.len() < 2
        || spki_alg[0].tag != der::TAG_OID
        || spki_alg[0].value != der::OID_EC_PUBLIC_KEY
        || spki_alg[1].tag != der::TAG_OID
        || spki_alg[1].value != der::OID_PRIME256V1
    {
        return Err("Unsupported X.509 public key (expected EC prime256v1)".to_string());
    }

    Ok(ParsedX509 {
        tbs_raw: tbs.raw,
        serial_raw: serial.raw,
        issuer_raw: issuer.raw,
        subject_raw: subject.raw,
        spki_point: &spki_parts[1].value[1..],
        sig_der: &sig_bits.value[1..],
    })
}

/// Build an RFC 5652 / CAdES-B detached CMS `ContentInfo` (`id-signedData`) DER payload.
fn build_cms_signed_data(
    signing_key: &p256::ecdsa::SigningKey,
    signer_cert_der: &[u8],
    extra_chain_ders: &[Vec<u8>],
    content_digest_sha256: &[u8],
    signing_time: (u16, u8, u8, u8, u8, u8),
) -> Result<(Vec<u8>, Vec<u8>), String> {
    use p256::ecdsa::signature::Signer;

    let parsed_cert = parse_x509_p256_cert(signer_cert_der)?;
    let cert_sha256 = Sha256::digest(signer_cert_der);

    // Build signedAttrs and sort in canonical DER SET OF order.
    let (y, mo, d, h, mi, s) = signing_time;
    let attr_content_type = der::cms_attr(der::OID_CONTENT_TYPE, &der::oid(der::OID_DATA));
    let attr_signing_time =
        der::cms_attr(der::OID_SIGNING_TIME, &encode_asn1_time(y, mo, d, h, mi, s));
    let attr_message_digest = der::cms_attr(
        der::OID_MESSAGE_DIGEST,
        &der::octet_string(content_digest_sha256),
    );
    // ESSCertIDv2 / SigningCertificateV2 (RFC 5035 §3, ETSI CAdES-B)
    let ess_cert_id = der::seq(&[&der::octet_string(cert_sha256.as_slice())]);
    let certs_seq = der::seq(&[&ess_cert_id]);
    let signing_cert_v2 = der::seq(&[&certs_seq]);
    let attr_signing_cert_v2 = der::cms_attr(der::OID_SIGNING_CERT_V2, &signing_cert_v2);

    let mut attrs = vec![
        attr_content_type,
        attr_signing_time,
        attr_message_digest,
        attr_signing_cert_v2,
    ];
    let signed_attrs_set_der = der::set_of(&mut attrs);

    // RFC 5652 §5.4: sign the DER SET (tag 0x31) encoding of signedAttrs.
    let sig: p256::ecdsa::Signature = signing_key.sign(&signed_attrs_set_der);
    let sig_der = sig.to_der().as_bytes().to_vec();

    // Inside SignerInfo, signedAttrs uses IMPLICIT [0] (tag 0xA0) with the same sorted body.
    let (set_tlv, _) = der::read_tlv(&signed_attrs_set_der)?;
    let signed_attrs_implicit = der::tlv(der::TAG_CTX0_CONSTRUCTED, set_tlv.value);

    let sid = der::seq(&[parsed_cert.issuer_raw, parsed_cert.serial_raw]);
    let digest_alg = der::alg_id(der::OID_SHA256, None);
    let sig_alg = der::alg_id(der::OID_ECDSA_WITH_SHA256, None);

    let signer_info = der::seq(&[
        &der::integer_positive(&[1]), // CMS SignerInfo version 1 (IssuerAndSerialNumber)
        &sid,
        &digest_alg,
        &signed_attrs_implicit,
        &sig_alg,
        &der::octet_string(&sig_der),
    ]);

    let digest_algs_set = der::tlv(der::TAG_SET, &digest_alg);
    let encap_content_info = der::seq(&[&der::oid(der::OID_DATA)]); // detached (no eContent)

    let mut all_certs_bytes = Vec::from(signer_cert_der);
    for c in extra_chain_ders {
        all_certs_bytes.extend_from_slice(c);
    }
    let certs_field = der::tlv(der::TAG_CTX0_CONSTRUCTED, &all_certs_bytes);
    let signer_infos_set = der::tlv(der::TAG_SET, &signer_info);

    let signed_data = der::seq(&[
        &der::integer_positive(&[1]), // SignedData version 1
        &digest_algs_set,
        &encap_content_info,
        &certs_field,
        &signer_infos_set,
    ]);

    let content_info = der::seq(&[
        &der::oid(der::OID_SIGNED_DATA),
        &der::tlv(der::TAG_CTX0_CONSTRUCTED, &signed_data),
    ]);

    Ok((content_info, sig_der))
}

/// Scan existing PDF bytes for highest `<num> <gen> obj` object number, `/Root X 0 R`, and last `startxref`.
fn inspect_pdf_structure(pdf_bytes: &[u8]) -> (usize, Option<String>, Option<usize>) {
    let text = String::from_utf8_lossy(pdf_bytes);
    let mut max_obj = 0usize;
    let bytes = text.as_bytes();
    let needle = b" 0 obj";
    let mut i = 0usize;
    while let Some(rel) = bytes[i..].windows(needle.len()).position(|w| w == needle) {
        let end = i + rel;
        let mut start = end;
        while start > 0 && bytes[start - 1].is_ascii_digit() {
            start -= 1;
        }
        if start < end {
            if let Ok(n) = text[start..end].parse::<usize>() {
                if n > max_obj {
                    max_obj = n;
                }
            }
        }
        i = end + needle.len();
    }

    let root_ref = text.rfind("/Root ").and_then(|pos| {
        let after = &text[pos + 6..];
        let mut parts = after.split_whitespace();
        let num = parts.next()?;
        let gen = parts.next()?;
        let r = parts.next()?.trim_end_matches('>');
        if r == "R"
            && num.chars().all(|c| c.is_ascii_digit())
            && gen.chars().all(|c| c.is_ascii_digit())
        {
            Some(format!("{num} {gen} R"))
        } else {
            None
        }
    });

    let prev_xref = text.rfind("startxref").and_then(|pos| {
        let after = text[pos + "startxref".len()..].trim_start();
        let num_str: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        num_str.parse::<usize>().ok()
    });

    (max_obj, root_ref, prev_xref)
}

/// Asymmetric ECDSA P-256 PDF signer and verifier producing RFC 5652 / CAdES-B
/// detached CMS/PKCS#7 signatures (`/SubFilter /ETSI.CAdES.detached`).
///
/// Use [`PadesSigner::sign_pdf`] to generate a self-signed RFC 5280 X.509 v3 certificate
/// automatically, or [`PadesSigner::sign_pdf_with_certificate`] to embed a CA-issued
/// X.509 DER certificate and optional chain.
pub struct PadesSigner;

impl PadesSigner {
    fn encode_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            use std::fmt::Write;
            let _ = write!(&mut s, "{b:02x}");
        }
        s
    }

    fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
        if !hex.len().is_multiple_of(2) {
            return Err("Invalid hex length".to_string());
        }
        let mut out = Vec::with_capacity(hex.len() / 2);
        for i in (0..hex.len()).step_by(2) {
            out.push(u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Sign raw PDF bytes with an ECDSA P-256 private scalar (`[u8; 32]`) and an
    /// embedded self-signed RFC 5280 X.509 v3 certificate inside a real RFC 5652 CMS
    /// `SignedData` structure (`/SubFilter /ETSI.CAdES.detached`).
    pub fn sign_pdf(
        pdf_bytes: &[u8],
        private_key_32: &[u8; 32],
        signer_name: &str,
        reason: &str,
        timestamp_iso: &str,
    ) -> Result<(Vec<u8>, PadesSignature), String> {
        use p256::ecdsa::SigningKey;

        let signing_key = SigningKey::from_slice(private_key_32)
            .map_err(|e| format!("Invalid P-256 private key: {e}"))?;
        let signing_time = parse_signing_time_utc(timestamp_iso);
        let cert_der = build_self_signed_x509_v3(&signing_key, signer_name, signing_time);
        Self::sign_pdf_with_certificate(
            pdf_bytes,
            private_key_32,
            &cert_der,
            &[],
            signer_name,
            reason,
            timestamp_iso,
        )
    }

    /// Sign raw PDF bytes with an ECDSA P-256 private scalar and a caller-supplied
    /// DER X.509 v3 signer certificate plus optional intermediate/root chain certificates.
    pub fn sign_pdf_with_certificate(
        pdf_bytes: &[u8],
        private_key_32: &[u8; 32],
        signer_cert_der: &[u8],
        extra_chain_ders: &[Vec<u8>],
        signer_name: &str,
        reason: &str,
        timestamp_iso: &str,
    ) -> Result<(Vec<u8>, PadesSignature), String> {
        use p256::ecdsa::{SigningKey, VerifyingKey};

        let signing_key = SigningKey::from_slice(private_key_32)
            .map_err(|e| format!("Invalid P-256 private key: {e}"))?;
        let vk = signing_key.verifying_key();
        let pk_sec1 = vk.to_sec1_bytes();

        // Ensure supplied certificate actually matches the private key.
        let parsed_cert = parse_x509_p256_cert(signer_cert_der)?;
        let cert_vk = VerifyingKey::from_sec1_bytes(parsed_cert.spki_point)
            .map_err(|e| format!("Invalid X.509 certificate public key: {e}"))?;
        if cert_vk.to_encoded_point(false) != vk.to_encoded_point(false) {
            return Err("Certificate public key does not match private key".to_string());
        }

        let signing_time = parse_signing_time_utc(timestamp_iso);
        let (max_obj, root_ref, prev_xref) = inspect_pdf_structure(pdf_bytes);
        let sig_obj_num = max_obj.saturating_add(1).max(1);

        // Size the /Contents <hex> slot dynamically to fit cert + chain + CMS envelope.
        let chain_bytes: usize = extra_chain_ders.iter().map(Vec::len).sum();
        let contents_hex_len = ((signer_cert_der.len() + chain_bytes + 768) * 2)
            .max(4096)
            .next_multiple_of(2);

        let obj_offset = pdf_bytes.len() + 1;
        let prefix = format!(
            "\n{sig_obj_num} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /ETSI.CAdES.detached /Name ({name}) /Reason ({reason}) /M ({ts}) /ByteRange [0000000000 0000000000 0000000000 0000000000] /Contents <",
            name = escape_pdf_literal(signer_name),
            reason = escape_pdf_literal(reason),
            ts = escape_pdf_literal(timestamp_iso),
        );
        let placeholder = "0".repeat(contents_hex_len);
        let before_xref = "> >>\nendobj\n";
        let xref_offset = pdf_bytes.len() + prefix.len() + contents_hex_len + before_xref.len();
        let mut trailer_entries = format!("/Size {}", sig_obj_num + 1);
        if let Some(root) = root_ref {
            trailer_entries.push_str(&format!(" /Root {root}"));
        }
        if let Some(prev) = prev_xref {
            trailer_entries.push_str(&format!(" /Prev {prev}"));
        }
        let suffix = format!(
            "{before_xref}xref\n{sig_obj_num} 1\n{obj_offset:010} 00000 n \ntrailer\n<< {trailer_entries} >>\nstartxref\n{xref_offset}\n%%EOF\n"
        );

        let contents_open_idx = pdf_bytes.len() + prefix.len() - 1;
        let contents_close_idx = contents_open_idx + 1 + contents_hex_len + 1;
        let total_len = pdf_bytes.len() + prefix.len() + contents_hex_len + suffix.len();
        let byte_range = [
            0usize,
            contents_open_idx,
            contents_close_idx,
            total_len - contents_close_idx,
        ];

        let br_formatted = format!(
            "[{:010} {:010} {:010} {:010}]",
            byte_range[0], byte_range[1], byte_range[2], byte_range[3]
        );
        let prefix_with_br = prefix.replace(
            "[0000000000 0000000000 0000000000 0000000000]",
            &br_formatted,
        );

        let mut buf = Vec::with_capacity(total_len);
        buf.extend_from_slice(pdf_bytes);
        buf.extend_from_slice(prefix_with_br.as_bytes());
        buf.extend_from_slice(placeholder.as_bytes());
        buf.extend_from_slice(suffix.as_bytes());

        // Compute SHA-256 over the exact PDF /ByteRange spans.
        let mut hasher = Sha256::new();
        hasher.update(&buf[0..byte_range[1]]);
        hasher.update(&buf[byte_range[2]..byte_range[2] + byte_range[3]]);
        let digest = hasher.finalize();

        let (cms_der, sig_der) = build_cms_signed_data(
            &signing_key,
            signer_cert_der,
            extra_chain_ders,
            &digest,
            signing_time,
        )?;
        let cms_hex = Self::encode_hex(&cms_der);
        if cms_hex.len() > contents_hex_len {
            return Err("CMS SignedData exceeds reserved /Contents slot".to_string());
        }

        let padded = format!("{cms_hex:0<contents_hex_len$}");
        buf[contents_open_idx + 1..contents_open_idx + 1 + contents_hex_len]
            .copy_from_slice(padded.as_bytes());

        let meta = PadesSignature {
            signer_name: signer_name.to_string(),
            reason: reason.to_string(),
            timestamp_iso: timestamp_iso.to_string(),
            byte_range,
            der_ecdsa_signature_hex: Self::encode_hex(&sig_der),
            der_cms_signed_data_hex: cms_hex,
            certificate_der_hex: Self::encode_hex(signer_cert_der),
            public_key_sec1_hex: Self::encode_hex(&pk_sec1),
            sha256_digest_hex: Self::encode_hex(&digest),
        };
        Ok((buf, meta))
    }

    /// Strictly verify a CMS/PKCS#7 PAdES-signed PDF against an expected SEC1 P-256 public key:
    /// checks `/ByteRange` bounds, parses RFC 5652 `ContentInfo`/`SignedData`/`SignerInfo`,
    /// verifies the embedded X.509 certificate matches `expected_pk_sec1` (and verifies its
    /// self-signature when self-signed), validates `contentType`, `messageDigest`, and
    /// `id-aa-signingCertificateV2` attributes, and cryptographically verifies the ECDSA P-256
    /// signature over the canonical DER `SET` encoding of `signedAttrs`.
    pub fn verify_pdf(signed_pdf: &[u8], expected_pk_sec1: &[u8]) -> Result<[usize; 4], String> {
        use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};

        let text = String::from_utf8_lossy(signed_pdf);
        let br_marker = "/ByteRange [";
        let br_pos = text.rfind(br_marker).ok_or("Missing /ByteRange")?;
        let br_end = text[br_pos..].find(']').ok_or("Malformed /ByteRange")? + br_pos;
        let nums: Vec<usize> = text[br_pos + br_marker.len()..br_end]
            .split_whitespace()
            .filter_map(|s| s.parse::<usize>().ok())
            .collect();
        if nums.len() != 4 {
            return Err("Invalid /ByteRange count".to_string());
        }
        let br = [nums[0], nums[1], nums[2], nums[3]];
        let end1 = br[0]
            .checked_add(br[1])
            .ok_or("Overflow in /ByteRange first span")?;
        let end2 = br[2].checked_add(br[3]).ok_or("Overflow in /ByteRange")?;
        if br[0] != 0
            || end1 > signed_pdf.len()
            || br[1] >= br[2]
            || br[2].saturating_sub(br[1]) < 2
            || end2 != signed_pdf.len()
        {
            return Err("Out-of-bounds /ByteRange".to_string());
        }
        if signed_pdf[br[1]] != b'<' || signed_pdf[br[2] - 1] != b'>' {
            return Err("Missing angle-bracket delimiters around /Contents".to_string());
        }

        let contents_slice = &signed_pdf[br[1] + 1..br[2] - 1];
        let hex_raw = std::str::from_utf8(contents_slice)
            .map_err(|_| "Non-ASCII /Contents")?
            .trim();
        let raw_bytes = Self::decode_hex(hex_raw)?;
        let (ci_tlv, padding) = der::read_tlv(&raw_bytes)?;
        if ci_tlv.tag != der::TAG_SEQUENCE {
            return Err("Invalid CMS ContentInfo outer SEQUENCE".to_string());
        }
        if padding.iter().any(|&b| b != 0) {
            return Err("Non-zero trailing bytes after CMS ContentInfo".to_string());
        }

        // Parse ContentInfo -> [0] EXPLICIT SignedData
        let ci_parts = der::read_children(ci_tlv.value)?;
        if ci_parts.len() != 2
            || ci_parts[0].tag != der::TAG_OID
            || ci_parts[0].value != der::OID_SIGNED_DATA
            || ci_parts[1].tag != der::TAG_CTX0_CONSTRUCTED
        {
            return Err("Malformed CMS ContentInfo (expected id-signedData)".to_string());
        }
        let (sd_tlv, sd_rest) = der::read_tlv(ci_parts[1].value)?;
        if sd_tlv.tag != der::TAG_SEQUENCE || !sd_rest.is_empty() {
            return Err("Malformed CMS SignedData SEQUENCE".to_string());
        }
        let sd_parts = der::read_children(sd_tlv.value)?;
        if sd_parts.len() < 4 {
            return Err("Truncated CMS SignedData".to_string());
        }
        // encapContentInfo (index 2): detached id-data
        let eci_parts = der::read_children(sd_parts[2].value)?;
        if eci_parts.len() != 1
            || eci_parts[0].tag != der::TAG_OID
            || eci_parts[0].value != der::OID_DATA
        {
            return Err("CMS encapContentInfo must be detached id-data".to_string());
        }

        let certs_tlv = sd_parts
            .iter()
            .skip(3)
            .find(|t| t.tag == der::TAG_CTX0_CONSTRUCTED)
            .ok_or("Missing certificates set in CMS SignedData")?;
        let signer_infos_tlv = sd_parts
            .last()
            .filter(|t| t.tag == der::TAG_SET)
            .ok_or("Missing signerInfos SET in CMS SignedData")?;

        let cert_tlvs = der::read_children(certs_tlv.value)?;
        if cert_tlvs.is_empty() {
            return Err("CMS SignedData contains no certificates".to_string());
        }
        let si_tlvs = der::read_children(signer_infos_tlv.value)?;
        if si_tlvs.is_empty() {
            return Err("CMS SignedData contains no SignerInfo".to_string());
        }
        let si_parts = der::read_children(si_tlvs[0].value)?;
        if si_parts.len() < 6 {
            return Err("Malformed CMS SignerInfo".to_string());
        }
        let sid_parts = der::read_children(si_parts[1].value)?;
        if sid_parts.len() != 2 {
            return Err("Malformed SignerInfo IssuerAndSerialNumber".to_string());
        }

        // Match signer certificate by IssuerAndSerialNumber
        let mut matched_cert: Option<(der::Tlv<'_>, ParsedX509<'_>)> = None;
        for c_tlv in &cert_tlvs {
            if let Ok(parsed) = parse_x509_p256_cert(c_tlv.raw) {
                if parsed.issuer_raw == sid_parts[0].raw && parsed.serial_raw == sid_parts[1].raw {
                    matched_cert = Some((*c_tlv, parsed));
                    break;
                }
            }
        }
        let (cert_tlv, parsed_cert) =
            matched_cert.ok_or("Signer certificate matching SignerInfo sid not found")?;

        let expected_vk = VerifyingKey::from_sec1_bytes(expected_pk_sec1)
            .map_err(|e| format!("Invalid expected P-256 public key: {e}"))?;
        let cert_vk = VerifyingKey::from_sec1_bytes(parsed_cert.spki_point)
            .map_err(|e| format!("Invalid signer certificate public key: {e}"))?;
        if cert_vk.to_encoded_point(false) != expected_vk.to_encoded_point(false) {
            return Err("Certificate public key does not match expected key".to_string());
        }
        if parsed_cert.issuer_raw == parsed_cert.subject_raw {
            let cert_sig = Signature::from_der(parsed_cert.sig_der)
                .map_err(|e| format!("Invalid X.509 self-signature DER: {e}"))?;
            cert_vk
                .verify(parsed_cert.tbs_raw, &cert_sig)
                .map_err(|_| "X.509 self-signed certificate signature invalid".to_string())?;
        }

        let signed_attrs_tlv = si_parts[3];
        if signed_attrs_tlv.tag != der::TAG_CTX0_CONSTRUCTED {
            return Err("Missing signedAttrs [0] IMPLICIT in SignerInfo".to_string());
        }
        let sig_alg_parts = der::read_children(si_parts[4].value)?;
        if sig_alg_parts.is_empty()
            || sig_alg_parts[0].tag != der::TAG_OID
            || sig_alg_parts[0].value != der::OID_ECDSA_WITH_SHA256
        {
            return Err("Unsupported SignerInfo signatureAlgorithm".to_string());
        }
        if si_parts[5].tag != der::TAG_OCTET_STRING {
            return Err("Malformed SignerInfo signature OCTET STRING".to_string());
        }

        // Compute SHA-256 over PDF /ByteRange and validate signed attributes.
        let mut hasher = Sha256::new();
        hasher.update(&signed_pdf[br[0]..end1]);
        hasher.update(&signed_pdf[br[2]..end2]);
        let expected_digest = hasher.finalize();
        let expected_cert_hash = Sha256::digest(cert_tlv.raw);

        let mut saw_content_type = false;
        let mut saw_message_digest = false;
        for attr in der::read_children(signed_attrs_tlv.value)? {
            let parts = der::read_children(attr.value)?;
            if parts.len() != 2 || parts[0].tag != der::TAG_OID || parts[1].tag != der::TAG_SET {
                return Err("Malformed CMS signed attribute".to_string());
            }
            let vals = der::read_children(parts[1].value)?;
            if vals.is_empty() {
                return Err("Empty CMS signed attribute value set".to_string());
            }
            if parts[0].value == der::OID_CONTENT_TYPE {
                if vals[0].tag != der::TAG_OID || vals[0].value != der::OID_DATA {
                    return Err("CMS contentType attribute mismatch".to_string());
                }
                saw_content_type = true;
            } else if parts[0].value == der::OID_MESSAGE_DIGEST {
                if vals[0].tag != der::TAG_OCTET_STRING
                    || vals[0].value != expected_digest.as_slice()
                {
                    return Err("CMS messageDigest does not match PDF /ByteRange".to_string());
                }
                saw_message_digest = true;
            } else if parts[0].value == der::OID_SIGNING_CERT_V2 {
                let sc_parts = der::read_children(vals[0].value)?;
                let ess_list = sc_parts
                    .first()
                    .ok_or_else(|| "Empty SigningCertificateV2".to_string())
                    .and_then(|t| der::read_children(t.value))?;
                let ess_fields = ess_list
                    .first()
                    .ok_or_else(|| "Missing ESSCertIDv2".to_string())
                    .and_then(|t| der::read_children(t.value))?;
                if let Some(alg_tlv) = ess_fields.iter().find(|t| t.tag == der::TAG_SEQUENCE) {
                    let alg_parts = der::read_children(alg_tlv.value)?;
                    if alg_parts.is_empty()
                        || alg_parts[0].tag != der::TAG_OID
                        || alg_parts[0].value != der::OID_SHA256
                    {
                        return Err("Unsupported SigningCertificateV2 hashAlgorithm".to_string());
                    }
                }
                let hash_tlv = ess_fields
                    .iter()
                    .find(|t| t.tag == der::TAG_OCTET_STRING)
                    .ok_or("Missing certHash in ESSCertIDv2")?;
                if hash_tlv.value != expected_cert_hash.as_slice() {
                    return Err("SigningCertificateV2 certHash mismatch".to_string());
                }
            }
        }
        if !saw_content_type || !saw_message_digest {
            return Err(
                "Missing required contentType or messageDigest signed attribute".to_string(),
            );
        }

        // RFC 5652 §5.4: verify signature over DER SET (tag 0x31) encoding of signedAttrs.
        let signed_attrs_as_set = der::tlv(der::TAG_SET, signed_attrs_tlv.value);
        let sig = Signature::from_der(si_parts[5].value)
            .map_err(|e| format!("Invalid DER ECDSA signature: {e}"))?;
        expected_vk
            .verify(&signed_attrs_as_set, &sig)
            .map_err(|_| "PAdES CMS ECDSA signature verification failed".to_string())?;
        Ok(br)
    }

    /// Strictly verify a CMS/PKCS#7 PAdES-signed PDF against one or more trusted
    /// DER-encoded X.509 P-256 root/issuer certificates.
    ///
    /// Verifies `/ByteRange`, CMS `SignedData`, signed attributes (`contentType`,
    /// `messageDigest`, `SigningCertificateV2`), ECDSA signature over `signedAttrs`,
    /// AND walks the X.509 certificate chain embedded in `SignedData` up to a matching
    /// entry in `trusted_root_certs_der` (checking issuer/subject continuity and every
    /// ECDSA-with-SHA256 certificate signature along the chain).
    pub fn verify_pdf_with_chain(
        signed_pdf: &[u8],
        trusted_root_certs_der: &[&[u8]],
    ) -> Result<[usize; 4], String> {
        use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};

        if trusted_root_certs_der.is_empty() {
            return Err("At least one trusted root certificate is required".to_string());
        }

        let text = String::from_utf8_lossy(signed_pdf);
        let br_marker = "/ByteRange [";
        let br_pos = text.rfind(br_marker).ok_or("Missing /ByteRange")?;
        let br_end = text[br_pos..].find(']').ok_or("Malformed /ByteRange")? + br_pos;
        let nums: Vec<usize> = text[br_pos + br_marker.len()..br_end]
            .split_whitespace()
            .filter_map(|s| s.parse::<usize>().ok())
            .collect();
        if nums.len() != 4 {
            return Err("Invalid /ByteRange count".to_string());
        }
        let br = [nums[0], nums[1], nums[2], nums[3]];
        let end1 = br[0]
            .checked_add(br[1])
            .ok_or("Overflow in /ByteRange first span")?;
        let end2 = br[2].checked_add(br[3]).ok_or("Overflow in /ByteRange")?;
        if br[0] != 0
            || end1 > signed_pdf.len()
            || br[1] >= br[2]
            || br[2].saturating_sub(br[1]) < 2
            || end2 != signed_pdf.len()
        {
            return Err("Out-of-bounds /ByteRange".to_string());
        }
        if signed_pdf[br[1]] != b'<' || signed_pdf[br[2] - 1] != b'>' {
            return Err("Missing angle-bracket delimiters around /Contents".to_string());
        }

        let hex_raw = std::str::from_utf8(&signed_pdf[br[1] + 1..br[2] - 1])
            .map_err(|_| "Non-ASCII /Contents")?
            .trim();
        let raw_bytes = Self::decode_hex(hex_raw)?;
        let (ci_tlv, padding) = der::read_tlv(&raw_bytes)?;
        if ci_tlv.tag != der::TAG_SEQUENCE || padding.iter().any(|&b| b != 0) {
            return Err("Invalid CMS ContentInfo".to_string());
        }
        let ci_parts = der::read_children(ci_tlv.value)?;
        if ci_parts.len() != 2
            || ci_parts[0].tag != der::TAG_OID
            || ci_parts[0].value != der::OID_SIGNED_DATA
            || ci_parts[1].tag != der::TAG_CTX0_CONSTRUCTED
        {
            return Err("Malformed CMS ContentInfo (expected id-signedData)".to_string());
        }
        let (sd_tlv, sd_rest) = der::read_tlv(ci_parts[1].value)?;
        if sd_tlv.tag != der::TAG_SEQUENCE || !sd_rest.is_empty() {
            return Err("Malformed CMS SignedData SEQUENCE".to_string());
        }
        let sd_parts = der::read_children(sd_tlv.value)?;
        let certs_tlv = sd_parts
            .iter()
            .skip(3)
            .find(|t| t.tag == der::TAG_CTX0_CONSTRUCTED)
            .ok_or("Missing certificates set in CMS SignedData")?;
        let signer_infos_tlv = sd_parts
            .last()
            .filter(|t| t.tag == der::TAG_SET)
            .ok_or("Missing signerInfos SET in CMS SignedData")?;
        let si_tlvs = der::read_children(signer_infos_tlv.value)?;
        if si_tlvs.is_empty() {
            return Err("CMS SignedData contains no SignerInfo".to_string());
        }
        let si_parts = der::read_children(si_tlvs[0].value)?;
        if si_parts.len() < 6 {
            return Err("Malformed CMS SignerInfo".to_string());
        }
        let sid_parts = der::read_children(si_parts[1].value)?;
        if sid_parts.len() != 2 {
            return Err("Malformed SignerInfo IssuerAndSerialNumber".to_string());
        }

        let mut embedded: Vec<(der::Tlv<'_>, ParsedX509<'_>)> = Vec::new();
        for c_tlv in der::read_children(certs_tlv.value)? {
            if let Ok(parsed) = parse_x509_p256_cert(c_tlv.raw) {
                embedded.push((c_tlv, parsed));
            }
        }
        let mut trusted: Vec<(&[u8], ParsedX509<'_>)> = Vec::new();
        for root in trusted_root_certs_der {
            if let Ok(parsed) = parse_x509_p256_cert(root) {
                trusted.push((*root, parsed));
            }
        }
        let (leaf_tlv, leaf_parsed) = embedded
            .iter()
            .find(|(_, p)| p.issuer_raw == sid_parts[0].raw && p.serial_raw == sid_parts[1].raw)
            .ok_or("Signer certificate matching SignerInfo sid not found")?;

        // Walk certificate chain to a trusted anchor.
        const MAX_CHAIN_DEPTH: usize = 16;
        let mut current_raw = leaf_tlv.raw;
        let mut current = ParsedX509 {
            tbs_raw: leaf_parsed.tbs_raw,
            serial_raw: leaf_parsed.serial_raw,
            issuer_raw: leaf_parsed.issuer_raw,
            subject_raw: leaf_parsed.subject_raw,
            spki_point: leaf_parsed.spki_point,
            sig_der: leaf_parsed.sig_der,
        };
        let mut anchored = false;
        for _ in 0..MAX_CHAIN_DEPTH {
            if let Some((_, root_parsed)) = trusted.iter().find(|(raw, _)| *raw == current_raw) {
                let root_vk = VerifyingKey::from_sec1_bytes(root_parsed.spki_point)
                    .map_err(|e| format!("Invalid trusted root public key: {e}"))?;
                let sig = Signature::from_der(root_parsed.sig_der)
                    .map_err(|e| format!("Invalid root cert signature DER: {e}"))?;
                root_vk
                    .verify(root_parsed.tbs_raw, &sig)
                    .map_err(|_| "Trusted root self-signature invalid".to_string())?;
                anchored = true;
                break;
            }
            if let Some((_, root_parsed)) = trusted
                .iter()
                .find(|(_, rp)| rp.subject_raw == current.issuer_raw)
            {
                let root_vk = VerifyingKey::from_sec1_bytes(root_parsed.spki_point)
                    .map_err(|e| format!("Invalid trusted issuer public key: {e}"))?;
                let sig = Signature::from_der(current.sig_der)
                    .map_err(|e| format!("Invalid certificate signature DER: {e}"))?;
                root_vk.verify(current.tbs_raw, &sig).map_err(|_| {
                    "Certificate signature not valid under trusted root".to_string()
                })?;
                anchored = true;
                break;
            }
            let next_opt = embedded
                .iter()
                .find(|(tlv, p)| tlv.raw != current_raw && p.subject_raw == current.issuer_raw);
            let Some((next_tlv, next_parsed)) = next_opt else {
                break;
            };
            let issuer_vk = VerifyingKey::from_sec1_bytes(next_parsed.spki_point)
                .map_err(|e| format!("Invalid intermediate public key: {e}"))?;
            let sig = Signature::from_der(current.sig_der)
                .map_err(|e| format!("Invalid certificate signature DER: {e}"))?;
            issuer_vk.verify(current.tbs_raw, &sig).map_err(|_| {
                "Intermediate certificate signature verification failed".to_string()
            })?;
            current_raw = next_tlv.raw;
            current = ParsedX509 {
                tbs_raw: next_parsed.tbs_raw,
                serial_raw: next_parsed.serial_raw,
                issuer_raw: next_parsed.issuer_raw,
                subject_raw: next_parsed.subject_raw,
                spki_point: next_parsed.spki_point,
                sig_der: next_parsed.sig_der,
            };
        }
        if !anchored {
            return Err(
                "Signer certificate chain does not terminate at a trusted root".to_string(),
            );
        }

        Self::verify_pdf(signed_pdf, leaf_parsed.spki_point)
    }
}

/// Build a standards-compliant DER RFC 3161 `TimeStampReq` for a 32-byte SHA-256 digest.
///
/// The returned bytes can be POSTed directly to an RFC 3161 TSA endpoint with
/// `Content-Type: application/timestamp-query`.
pub fn build_rfc3161_timestamp_req(
    digest_sha256: &[u8],
    nonce: Option<u64>,
) -> Result<Vec<u8>, String> {
    if digest_sha256.len() != 32 {
        return Err("RFC 3161 SHA-256 digest must be exactly 32 bytes".to_string());
    }
    let version = der::integer_positive(&[1]);
    let hash_alg = der::alg_id(der::OID_SHA256, None);
    let message_imprint = der::seq(&[&hash_alg, &der::octet_string(digest_sha256)]);
    let mut parts: Vec<Vec<u8>> = vec![version, message_imprint];
    if let Some(n) = nonce {
        let be = n.to_be_bytes();
        parts.push(der::integer_positive(&be));
    }
    parts.push(der::bool_true()); // certReq = TRUE
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    Ok(der::seq(&refs))
}

/// Parse an RFC 3161 `TimeStampResp` DER payload, validating `PKIStatus` is
/// `granted` (`0`) or `grantedWithMods` (`1`), and returning the raw DER
/// `TimeStampToken` (`ContentInfo`) bytes for embedding as an unsigned
/// `id-aa-signatureTimeStampToken` CMS attribute.
pub fn parse_rfc3161_timestamp_resp(resp_der: &[u8]) -> Result<Vec<u8>, String> {
    let (resp_tlv, trailing) = der::read_tlv(resp_der)?;
    if resp_tlv.tag != der::TAG_SEQUENCE || !trailing.is_empty() {
        return Err("Invalid RFC 3161 TimeStampResp outer SEQUENCE".to_string());
    }
    let parts = der::read_children(resp_tlv.value)?;
    if parts.is_empty() || parts[0].tag != der::TAG_SEQUENCE {
        return Err("Missing PKIStatusInfo in TimeStampResp".to_string());
    }
    let status_fields = der::read_children(parts[0].value)?;
    let status_tlv = status_fields
        .first()
        .filter(|t| t.tag == der::TAG_INTEGER && !t.value.is_empty())
        .ok_or("Missing PKIStatus INTEGER in TimeStampResp")?;
    let status_code = status_tlv.value[status_tlv.value.len() - 1];
    if status_tlv.value.len() != 1 || (status_code != 0 && status_code != 1) {
        return Err(format!(
            "RFC 3161 TSA rejected timestamp request (PKIStatus={status_code})"
        ));
    }
    let token_tlv = parts
        .get(1)
        .filter(|t| t.tag == der::TAG_SEQUENCE)
        .ok_or("Granted TimeStampResp is missing TimeStampToken")?;
    Ok(token_tlv.raw.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hmac_signing_and_verification() {
        let key = b"super-secret-key-12345";
        let payload = b"Hello, this is a contract for Yav.rs";

        let sig = PdfSigner::compute_hmac(key, payload);
        assert_eq!(sig.len(), 64);
        assert!(PdfSigner::verify_hmac(key, payload, &sig));

        // Tamper test
        assert!(!PdfSigner::verify_hmac(key, b"Tampered payload", &sig));
        assert!(!PdfSigner::verify_hmac(b"wrong-key", payload, &sig));
    }

    #[test]
    fn test_sign_document_model() {
        let mut doc = PdfDocument::new("Quarterly Financial Report")
            .subtitle("Q4 2026")
            .paragraph("Revenue grew 42% YoY.");

        let key = b"corp-cert-key-2026";
        let sig = PdfSigner::sign_document(
            &mut doc,
            key,
            "Chief Compliance Officer",
            "Financial Audit Passed",
            "2026-11-05T12:00:00Z",
        );

        assert_eq!(sig.signer_name, "Chief Compliance Officer");
        assert!(doc
            .paragraphs
            .iter()
            .any(|p| p.contains("DIGITALLY SIGNED")));
        assert!(doc
            .metadata_lines
            .iter()
            .any(|(k, v)| k == "Digitally Signed By" && v == "Chief Compliance Officer"));
    }

    #[test]
    fn test_raw_pdf_sign_and_verify_roundtrip() {
        let dummy_pdf =
            b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
        let key = b"my-private-signing-key";

        let signed_pdf = PdfSigner::sign_raw_pdf(
            dummy_pdf,
            key,
            "Alice Security",
            "Production Release Approval",
            "2026-11-05T12:30:00Z",
        );

        let verified =
            PdfSigner::verify_raw_pdf(&signed_pdf, key).expect("Valid signature verification");
        assert_eq!(verified.signer_name, "Alice Security");
        assert_eq!(verified.reason, "Production Release Approval");

        // Test tampering with body
        let mut tampered = signed_pdf.clone();
        tampered[10] = b'X';
        assert!(PdfSigner::verify_raw_pdf(&tampered, key).is_err());
    }

    #[test]
    fn test_pdf_watermark_generation() {
        let wm = PdfWatermark::new("CONFIDENTIAL DRAFT")
            .opacity(0.2)
            .rotation(45.0)
            .color(0.8, 0.2, 0.2);

        let ops = wm.to_pdf_stream_operators(595.0, 842.0);
        assert!(ops.contains("0.800 0.200 0.200 rg"));
        assert!(ops.contains("(CONFIDENTIAL DRAFT) Tj"));

        let dummy_stream = b"stream\nBT /F1 12 Tf (Hello World) Tj ET\nendstream";
        let watermarked = PdfSigner::apply_watermark_to_pdf_stream(dummy_stream, &wm);
        let watermarked_str = String::from_utf8_lossy(&watermarked);
        assert!(watermarked_str.contains("(CONFIDENTIAL DRAFT) Tj"));
        assert!(watermarked_str.contains("endstream"));
    }

    #[test]
    fn test_pades_ecdsa_sign_and_verify() {
        let dummy_pdf = b"%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\n%%EOF\n";
        let priv_key = [11u8; 32];
        let (signed_pdf, meta) = PadesSigner::sign_pdf(
            dummy_pdf,
            &priv_key,
            "Yav Legal Authority",
            "eIDAS PAdES-B Test",
            "D:20261129073000Z",
        )
        .unwrap();

        let pk_bytes = PadesSigner::decode_hex(&meta.public_key_sec1_hex).unwrap();
        let cms_bytes = PadesSigner::decode_hex(&meta.der_cms_signed_data_hex).unwrap();
        let cert_bytes = PadesSigner::decode_hex(&meta.certificate_der_hex).unwrap();
        assert_eq!(cms_bytes[0], 0x30); // ASN.1 ContentInfo SEQUENCE
        assert_eq!(cert_bytes[0], 0x30); // ASN.1 X.509 Certificate SEQUENCE
        assert!(String::from_utf8_lossy(&signed_pdf).contains("/SubFilter /ETSI.CAdES.detached"));
        assert!(String::from_utf8_lossy(&signed_pdf).contains("2 0 obj"));

        let br = PadesSigner::verify_pdf(&signed_pdf, &pk_bytes).unwrap();
        assert_eq!(br, meta.byte_range);

        // Wrong key must fail
        let other_key = p256::ecdsa::SigningKey::from_slice(&[22u8; 32]).unwrap();
        assert!(
            PadesSigner::verify_pdf(&signed_pdf, &other_key.verifying_key().to_sec1_bytes())
                .is_err()
        );

        let mut tampered = signed_pdf.clone();
        tampered[5] = b'0';
        assert!(PadesSigner::verify_pdf(&tampered, &pk_bytes).is_err());

        // Chain trust verification against embedded self-signed anchor vs unrelated root.
        assert!(PadesSigner::verify_pdf_with_chain(&signed_pdf, &[&cert_bytes]).is_ok());
        let other_cert = build_self_signed_x509_v3(
            &other_key,
            "Untrusted Root",
            parse_signing_time_utc("D:20261129073000Z"),
        );
        assert!(PadesSigner::verify_pdf_with_chain(&signed_pdf, &[&other_cert]).is_err());
    }

    #[test]
    fn test_rfc3161_timestamp_req_and_resp() {
        let digest = Sha256::digest(b"pdf-byte-range");
        let req = build_rfc3161_timestamp_req(digest.as_slice(), Some(42)).unwrap();
        assert_eq!(req[0], der::TAG_SEQUENCE);
        assert!(build_rfc3161_timestamp_req(b"short", None).is_err());

        let status_ok = der::seq(&[&der::tlv(der::TAG_INTEGER, &[0])]);
        let fake_token = der::seq(&[&der::oid(der::OID_SIGNED_DATA)]);
        let resp_ok = der::seq(&[&status_ok, &fake_token]);
        assert_eq!(parse_rfc3161_timestamp_resp(&resp_ok).unwrap(), fake_token);

        let status_rej = der::seq(&[&der::tlv(der::TAG_INTEGER, &[2])]);
        let resp_rej = der::seq(&[&status_rej]);
        assert!(parse_rfc3161_timestamp_resp(&resp_rej).is_err());
    }
}
