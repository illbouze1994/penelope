//! ファイルの中身を安全に広げる所。文字の種類の見分け、zip、Excel の表。
use anyhow::{Context, Result, bail};
use std::{io::{Cursor, Read}, path::Path};

const XML_MAX: u64 = 300 << 20;
pub fn broken() -> &'static str { crate::l("ファイルが壊れているようで、読めませんでした。", "The file seems to be damaged and could not be read.") }

/// 文字の種類（UTF-8、UTF-16、Shift_JIS など）を見分けて読む。
pub fn decode(b: &[u8], named: Option<&str>) -> String {
    if let Some((e, n)) = encoding_rs::Encoding::for_bom(b) { return e.decode_without_bom_handling(&b[n..]).0.into_owned(); }
    if let Ok(t) = std::str::from_utf8(b) { return t.into(); }
    if let Some(e) = named.and_then(|x| encoding_rs::Encoding::for_label(x.as_bytes())) { return e.decode(b).0.into_owned(); }
    let mut d = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    d.feed(b, true);
    d.guess(None, chardetng::Utf8Detection::Allow).decode(b).0.into_owned()
}
pub fn squash(t: &str) -> String { t.split_whitespace().collect::<Vec<_>>().join(" ") }

/// 広げた大きさに上限を置いて読む zip。小さく見せかけて巨大になるファイルは、開くときに断る。
pub struct Zip { z: zip::ZipArchive<Cursor<Vec<u8>>>, left: u64 }
impl Zip {
    pub fn open(b: Vec<u8>) -> Result<Self> {
        let mut z = zip::ZipArchive::new(Cursor::new(b)).context(broken())?;
        if z.len() > 50_000 { bail!(crate::l("ファイルの中身が多すぎます。", "The file contains too many parts.")); }
        let mut total = 0u64;
        for i in 0..z.len() {
            let f = z.by_index(i).context(broken())?;
            let name = f.name().context(broken())?.into_owned();
            if !Path::new(&name).extension().is_some_and(|x| ["xml", "rels", "html", "xhtml", "htm", "opf", "json"].iter().any(|y| x.eq_ignore_ascii_case(y))) { continue; }
            total += std::io::copy(&mut f.take(XML_MAX + 1 - total.min(XML_MAX)), &mut std::io::sink()).context(broken())?;
            if total > XML_MAX { bail!(crate::l("広げると大きくなりすぎるファイルなので、読むのをやめました。", "The file is too large when unpacked.")); }
        }
        Ok(Self { z, left: 2 * XML_MAX })
    }
    pub fn has(&self, n: &str) -> bool { self.z.index_for_name(n).is_some() }
    pub fn names(&self) -> Vec<String> { self.z.file_names().flatten().map(|x| x.into_owned()).collect() }
    pub fn get(&mut self, n: &str) -> Option<String> {
        let f = self.z.by_name(n).ok()?;
        let mut b = vec![];
        f.take(self.left).read_to_end(&mut b).ok()?;
        self.left = self.left.saturating_sub(b.len() as u64);
        Some(decode(&b, None))
    }
}

/// Excel のシートごとの表。
pub fn sheets(b: Vec<u8>, max: usize) -> Result<Vec<(String, Vec<Vec<String>>)>> {
    use calamine::{DataRef, Reader as _, Xlsx};
    let mut x: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(b)).map_err(|e: calamine::XlsxError| anyhow::anyhow!("Excelのファイルが読めませんでした: {e}"))?;
    let (mut out, mut n) = (vec![], 0usize);
    for s in x.sheet_names() {
        let Ok(mut r) = x.worksheet_cells_reader(&s) else { continue };       // グラフだけのシートなど
        let (mut rows, mut row): (Vec<Vec<String>>, Option<u32>) = (vec![], None);
        while let Some(c) = r.next_cell().map_err(|_| anyhow::anyhow!(broken()))? {
            let (i, j) = c.get_position();
            let t = match c.get_value() {
                DataRef::Empty | DataRef::Error(_) => continue,
                DataRef::Int(v) => v.to_string(), DataRef::Float(v) => v.to_string(), DataRef::Bool(v) => v.to_string(),
                DataRef::String(v) | DataRef::DateTimeIso(v) | DataRef::DurationIso(v) => squash(v), DataRef::SharedString(v) => squash(v),
                DataRef::DateTime(v) => { let (y, m, d, h, mi, ..) = v.to_ymd_hms_milli(); if h + mi > 0 { format!("{y}-{m:02}-{d:02} {h:02}:{mi:02}") } else { format!("{y}-{m:02}-{d:02}") } }
            };
            if t.is_empty() || j > 2000 { continue; }
            n += t.len();
            if n > max { bail!(crate::l("文字が多すぎます。分けて入れてください。", "There is too much text. Please split it.")); }
            if row != Some(i) { rows.push(vec![]); row = Some(i); }
            let v = rows.last_mut().unwrap();
            if v.len() <= j as usize { v.resize(j as usize + 1, String::new()); }
            v[j as usize] = t;
        }
        out.push((s, rows));
    }
    Ok(out)
}
