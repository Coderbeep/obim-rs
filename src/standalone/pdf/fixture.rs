//! Small, deterministic PDF with selectable text, vector artwork, an outline,
//! page links, a harmless web link and deliberately mixed crop boxes.
use std::fmt::Write;

pub(in crate::standalone) fn document(title: &str, count: usize, rotate: bool) -> Vec<u8> {
    assert!((1..=2000).contains(&count));
    let pages = (0..count)
        .map(|i| format!("{} 0 R", 10 + 2 * i))
        .collect::<Vec<_>>()
        .join(" ");
    let second = if count > 1 { 12 } else { 10 };
    let mut objects=vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>".to_string(),
        format!("<< /Type /Pages /Count {count} /Kids [{pages}] >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into(),
        "<< /Type /Outlines /Count 2 /First 6 0 R /Last 7 0 R >>".into(),
        "<< /Title (A clear night) /Parent 5 0 R /Next 7 0 R /Dest [10 0 R /Fit] >>".into(),
        format!("<< /Title (The summer triangle) /Parent 5 0 R /Prev 6 0 R /Dest [{second} 0 R /Fit] >>"),
        format!("<< /Type /Annot /Subtype /Link /Rect [45 505 185 523] /Border [0 0 0] /A << /S /GoTo /D [{second} 0 R /Fit] >> >>"),
        "<< /Type /Annot /Subtype /Link /Rect [45 84 179 100] /Border [0 0 0] /A << /S /URI /URI (https://example.org/sky) >> >>".into(),
    ];
    for index in 0..count {
        let turn = if rotate { (index % 4) * 90 } else { 0 };
        let links = if index == 0 {
            "/Annots [8 0 R 9 0 R]"
        } else {
            ""
        };
        let crop = if index == 0 {
            "0 0 510 680"
        } else {
            "5 8 505 670"
        };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 510 680] /CropBox [{crop}] /Rotate {turn} /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> {links} /Contents {} 0 R >>",11+2*index));
        let heading = match index % 4 {
            0 => title,
            1 => "The summer triangle",
            2 => "Finding the pole",
            _ => "Reading a star chart",
        };
        let chapter = index + 1;
        let mut content=format!("\
0.14 0.30 0.47 rg BT /F2 9 Tf 46 630 Td (OBSERVING     /     FIELD GUIDE                                      NIGHT SKY      {chapter:02}) Tj ET
0.70 0.74 0.81 RG 0.65 w 46 615 m 464 615 l S
0.07 0.13 0.23 rg BT /F2 28 Tf 46 572 Td ({heading}) Tj ET
0.25 0.29 0.35 rg BT /F1 12 Tf 46 546 Td (Begin with three bright stars and a clear view of the eastern horizon.) Tj ET
0.08 0.35 0.62 rg BT /F2 10 Tf 46 510 Td (The summer triangle   >) Tj ET
0.075 0.135 0.235 rg 46 250 418 242 re f
0.14 0.22 0.35 RG 0.5 w\n");
        for x in (74..464).step_by(45) {
            writeln!(content, "{x} 250 m {x} 492 l S").unwrap();
        }
        for y in (278..492).step_by(45) {
            writeln!(content, "46 {y} m 464 {y} l S").unwrap();
        }
        content.push_str("0.68 0.79 0.89 rg\n");
        for n in 0..132 {
            let x = (n * n * 21 + 97 * n + index * 17) % 398 + 56;
            let y = (n * 31 + n * n * 17 + index * 3) % 222 + 260;
            let r = if n % 4 == 0 { 1.6 } else { 0.8 };
            writeln!(content, "{x} {y} {r} {r} re f").unwrap();
        }
        content.push_str("\
0.45 0.70 0.83 RG 1.2 w 152 404 m 285 445 l 330 300 l h S
0.95 0.98 1 rg
148 400 8 8 re f 281 441 8 8 re f 326 296 8 8 re f
BT /F2 10 Tf 110 414 Td (Vega) Tj ET
BT /F2 10 Tf 299 445 Td (Deneb) Tj ET
BT /F2 10 Tf 343 296 Td (Altair) Tj ET
0.08 0.14 0.24 rg BT /F2 15 Tf 46 211 Td (Before you start) Tj ET
0.24 0.29 0.35 rg BT /F1 11 Tf 46 188 Td (Give your eyes a few minutes to adjust. Face east, away from street lights.) Tj ET
BT /F1 11 Tf 46 169 Td (Sketch the brightest points before you check the chart.) Tj ET
BT /F1 11 Tf 46 150 Td (Record the time and place in your field notes.) Tj ET
0.08 0.35 0.62 rg BT /F2 10 Tf 46 89 Td (Further reading) Tj ET
0.70 0.74 0.81 RG 0.65 w 46 62 m 464 62 l S
0.24 0.29 0.35 rg BT /F1 9 Tf 46 41 Td (Clear skies   /   Observing handbook) Tj ET\n");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ));
    }
    let mut data = "%PDF-1.6\n".to_string();
    let size = objects.len() + 1;
    let mut xref = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for (i, obj) in objects.iter().enumerate() {
        writeln!(xref, "{:010} 00000 n ", data.len()).unwrap();
        writeln!(data, "{} 0 obj\n{obj}\nendobj", i + 1).unwrap();
    }
    let start = data.len();
    write!(
        data,
        "{xref}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    )
    .unwrap();
    data.into_bytes()
}

/// Generate test-only data using the existing fixture writer. Only PDFKit
/// receives a password when opening the resulting file.
pub(in crate::standalone::pdf) fn protect(doc: &mut lopdf::Document, user_password: &str) {
    protect_with_permissions(doc, user_password, lopdf::Permissions::all());
}

pub(in crate::standalone::pdf) fn protect_with_permissions(
    doc: &mut lopdf::Document,
    user_password: &str,
    permissions: lopdf::Permissions,
) {
    use lopdf::{
        EncryptionState, EncryptionVersion,
        encryption::crypt_filters::{Aes256CryptFilter, CryptFilter},
    };
    use std::{collections::BTreeMap, sync::Arc};
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let mut key = [0u8; 32];
    for block in key.as_chunks_mut::<16>().0 {
        *block = *uuid::Uuid::new_v4().as_bytes();
    }
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &key,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "Fixture owner",
        user_password,
        permissions,
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
}
