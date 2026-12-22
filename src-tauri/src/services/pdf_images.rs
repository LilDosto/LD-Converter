//! printpdf çıktısına gerçek PDF görsel XObject'leri, tıklanabilir köprüler (/Subtype /Link)
//! ve PDF Yer İşaretleri (/Outlines) enjekte eder (saf Rust, `lopdf`).

use lopdf::{Dictionary, Document, Object, Stream, StringFormat};

pub struct Placement {
    pub page: u32,
    pub x_mm: f32,
    pub y_mm: f32,
    pub width_mm: f32,
    pub height_mm: f32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct LinkAnnotation {
    pub page: u32,
    pub x_mm: f32,
    pub y_mm: f32,
    pub width_mm: f32,
    pub height_mm: f32,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct OutlineEntry {
    pub title: String,
    pub level: u8,
    pub page: u32,
    pub y_mm: f32,
}

fn mm_to_pt(value: f32) -> f32 {
    value / 25.4 * 72.0
}

fn encode_jpeg(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let rgb = crate::services::image_engine::ImageEngine::flatten_on_white(&decoded);
    let (width, height) = rgb.dimensions();
    let mut output = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 88);
    encoder.encode_image(&rgb).ok()?;
    Some((output, width, height))
}

fn pdf_text_string(text: &str) -> Object {
    if text.is_ascii() {
        Object::String(text.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut utf16be = Vec::with_capacity(2 + text.len() * 2);
        utf16be.extend_from_slice(&[0xFE, 0xFF]);
        for unit in text.encode_utf16() {
            utf16be.extend_from_slice(&unit.to_be_bytes());
        }
        Object::String(utf16be, StringFormat::Hexadecimal)
    }
}

fn resolve_dict(document: &Document, object: Option<&Object>) -> Dictionary {
    match object {
        Some(Object::Dictionary(dict)) => dict.clone(),
        Some(Object::Reference(id)) => document
            .get_object(*id)
            .ok()
            .and_then(|object| object.as_dict().ok())
            .cloned()
            .unwrap_or_default(),
        _ => Dictionary::new(),
    }
}

fn page_resources(document: &Document, page_id: lopdf::ObjectId) -> Dictionary {
    let mut current = page_id;
    for _ in 0..8 {
        let Some(dict) = document
            .get_object(current)
            .ok()
            .and_then(|object| object.as_dict().ok())
        else {
            break;
        };
        if let Ok(resources) = dict.get(b"Resources") {
            return resolve_dict(document, Some(resources));
        }
        match dict.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => break,
        }
    }
    Dictionary::new()
}

pub fn inject(pdf: &[u8], placements: &[Placement]) -> Vec<u8> {
    inject_corporate(pdf, placements, &[], &[])
}

pub fn inject_corporate(
    pdf: &[u8],
    placements: &[Placement],
    links: &[LinkAnnotation],
    outlines: &[OutlineEntry],
) -> Vec<u8> {
    if placements.is_empty() && links.is_empty() && outlines.is_empty() {
        return pdf.to_vec();
    }
    let Ok(mut document) = Document::load_mem(pdf) else {
        return pdf.to_vec();
    };
    let pages = document.get_pages();

    for (index, placement) in placements.iter().enumerate() {
        let Some(page_id) = pages.get(&placement.page).copied() else {
            continue;
        };
        let Some((jpeg, width, height)) = encode_jpeg(&placement.bytes) else {
            continue;
        };

        let mut image_dict = Dictionary::new();
        image_dict.set("Type", Object::Name(b"XObject".to_vec()));
        image_dict.set("Subtype", Object::Name(b"Image".to_vec()));
        image_dict.set("Width", Object::Integer(width as i64));
        image_dict.set("Height", Object::Integer(height as i64));
        image_dict.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
        image_dict.set("BitsPerComponent", Object::Integer(8));
        image_dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));

        let mut stream = Stream::new(image_dict, jpeg);
        stream.allows_compression = false;
        let image_id = document.add_object(stream);

        let name = format!("LdIm{}", index);

        // Kaynakları (miras dahil) klonla, XObject'i ekle, sayfaya doğrudan yaz.
        let mut resources = page_resources(&document, page_id);
        let mut xobjects = resolve_dict(&document, resources.get(b"XObject").ok());
        xobjects.set(name.clone(), Object::Reference(image_id));
        resources.set("XObject", Object::Dictionary(xobjects));

        if let Ok(page) = document.get_object_mut(page_id) {
            if let Ok(dict) = page.as_dict_mut() {
                dict.set("Resources", Object::Dictionary(resources));
            }
        }

        let width_pt = mm_to_pt(placement.width_mm);
        let height_pt = mm_to_pt(placement.height_mm);
        let x_pt = mm_to_pt(placement.x_mm);
        let y_pt = mm_to_pt(placement.y_mm);
        let content = format!(
            "q {} 0 0 {} {} {} cm /{} Do Q\n",
            width_pt, height_pt, x_pt, y_pt, name
        );

        let content_id = document.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        if let Ok(page) = document.get_object_mut(page_id) {
            if let Ok(dict) = page.as_dict_mut() {
                match dict.get_mut(b"Contents") {
                    Ok(Object::Reference(existing)) => {
                        let existing = *existing;
                        dict.set(
                            "Contents",
                            Object::Array(vec![
                                Object::Reference(existing),
                                Object::Reference(content_id),
                            ]),
                        );
                    }
                    Ok(Object::Array(array)) => array.push(Object::Reference(content_id)),
                    _ => dict.set("Contents", Object::Reference(content_id)),
                }
            }
        }
    }

    // Tıklanabilir URI bağlantıları (/Subtype /Link)
    for link in links {
        let Some(page_id) = pages.get(&link.page).copied() else {
            continue;
        };
        let x1 = mm_to_pt(link.x_mm);
        let y1 = mm_to_pt(link.y_mm);
        let x2 = mm_to_pt(link.x_mm + link.width_mm.max(1.0));
        let y2 = mm_to_pt(link.y_mm + link.height_mm.max(2.0));

        let mut action_dict = Dictionary::new();
        action_dict.set("Type", Object::Name(b"Action".to_vec()));
        action_dict.set("S", Object::Name(b"URI".to_vec()));
        action_dict.set(
            "URI",
            Object::String(link.url.as_bytes().to_vec(), StringFormat::Literal),
        );

        let mut annot_dict = Dictionary::new();
        annot_dict.set("Type", Object::Name(b"Annot".to_vec()));
        annot_dict.set("Subtype", Object::Name(b"Link".to_vec()));
        annot_dict.set(
            "Rect",
            Object::Array(vec![x1.into(), y1.into(), x2.into(), y2.into()]),
        );
        annot_dict.set(
            "Border",
            Object::Array(vec![Object::Integer(0), Object::Integer(0), Object::Integer(0)]),
        );
        annot_dict.set("A", Object::Dictionary(action_dict));

        let annot_id = document.add_object(Object::Dictionary(annot_dict));
        if let Ok(page) = document.get_object_mut(page_id) {
            if let Ok(dict) = page.as_dict_mut() {
                match dict.get_mut(b"Annots") {
                    Ok(Object::Array(arr)) => arr.push(Object::Reference(annot_id)),
                    _ => dict.set("Annots", Object::Array(vec![Object::Reference(annot_id)])),
                }
            }
        }
    }

    // Başlıklardan otomatik İçindekiler / Yer İşaretleri (/Outlines)
    let valid_outlines: Vec<&OutlineEntry> = outlines
        .iter()
        .filter(|entry| !entry.title.trim().is_empty() && pages.contains_key(&entry.page))
        .collect();

    if !valid_outlines.is_empty() {
        let outlines_id = document.new_object_id();
        let item_ids: Vec<lopdf::ObjectId> = (0..valid_outlines.len())
            .map(|_| document.new_object_id())
            .collect();

        for (i, entry) in valid_outlines.iter().enumerate() {
            let Some(&page_id) = pages.get(&entry.page) else {
                continue;
            };
            let prefix = match entry.level {
                2 => "  ",
                3 => "    ",
                _ => "",
            };
            let title = format!("{}{}", prefix, entry.title.trim());
            let mut item = Dictionary::new();
            item.set("Title", pdf_text_string(&title));
            item.set("Parent", Object::Reference(outlines_id));
            if i > 0 {
                item.set("Prev", Object::Reference(item_ids[i - 1]));
            }
            if i + 1 < item_ids.len() {
                item.set("Next", Object::Reference(item_ids[i + 1]));
            }
            item.set(
                "Dest",
                Object::Array(vec![
                    Object::Reference(page_id),
                    Object::Name(b"XYZ".to_vec()),
                    Object::Integer(0),
                    Object::Real(mm_to_pt(entry.y_mm)),
                    Object::Null,
                ]),
            );
            document
                .objects
                .insert(item_ids[i], Object::Dictionary(item));
        }

        if let (Some(&first_id), Some(&last_id)) = (item_ids.first(), item_ids.last()) {
            let mut outlines_dict = Dictionary::new();
            outlines_dict.set("Type", Object::Name(b"Outlines".to_vec()));
            outlines_dict.set("First", Object::Reference(first_id));
            outlines_dict.set("Last", Object::Reference(last_id));
            outlines_dict.set("Count", Object::Integer(item_ids.len() as i64));
            document
                .objects
                .insert(outlines_id, Object::Dictionary(outlines_dict));

            if let Ok(Object::Reference(root_id)) = document.trailer.get(b"Root").cloned() {
                if let Ok(root_obj) = document.get_object_mut(root_id) {
                    if let Ok(root_dict) = root_obj.as_dict_mut() {
                        root_dict.set("Outlines", Object::Reference(outlines_id));
                        root_dict.set("PageMode", Object::Name(b"UseOutlines".to_vec()));
                    }
                }
            }
        }
    }

    let mut output = Vec::new();
    if document.save_to(&mut output).is_err() {
        return pdf.to_vec();
    }
    output
}
