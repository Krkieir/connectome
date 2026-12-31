use std::io::{Read, Seek, SeekFrom};

use flate2::read::DeflateDecoder;

use crate::CoreError;
use crate::export::html::crc32;

const EOCD_SIG: u32 = 0x0605_4B50;
const ZIP64_EOCD_LOCATOR_SIG: u32 = 0x0706_4B50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4B50;
const CD_HEADER_SIG: u32 = 0x0201_4B50;
const LOCAL_HEADER_SIG: u32 = 0x0403_4B50;
const ZIP64_EXTRA_ID: u16 = 0x0001;

const MAX_EOCD_SEARCH: u64 = 65_535 + 22;

#[derive(Debug, Clone)]
pub(crate) struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
    pub is_dir: bool,
}

pub(crate) struct ZipArchive<R> {
    reader: R,
    entries: Vec<ZipEntry>,
}

fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64(buf: &[u8], off: usize) -> Option<u64> {
    let bytes: [u8; 8] = buf.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn normalize_entry_name(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let mut out = String::with_capacity(normalized.len());
    let mut prev_slash = false;
    for ch in normalized.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
            }
            prev_slash = true;
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    out.trim_start_matches("./").to_string()
}

fn invalid_zip(msg: impl Into<String>) -> CoreError {
    CoreError::Sync(format!("Некорректный ZIP-архив: {}", msg.into()))
}

impl<R: Read + Seek> ZipArchive<R> {
    pub fn open(mut reader: R) -> Result<Self, CoreError> {
        let file_len = reader.seek(SeekFrom::End(0))?;
        if file_len < 22 {
            return Err(invalid_zip("файл слишком мал"));
        }

        let search_len = file_len.min(MAX_EOCD_SEARCH);
        let search_start = file_len - search_len;
        reader.seek(SeekFrom::Start(search_start))?;
        let mut tail = vec![0u8; search_len as usize];
        reader.read_exact(&mut tail)?;

        let mut eocd_rel: Option<usize> = None;
        for i in (0..=tail.len().saturating_sub(22)).rev() {
            if read_u32(&tail, i) == Some(EOCD_SIG) {
                let comment_len = read_u16(&tail, i + 20).unwrap_or(0) as usize;
                if i + 22 + comment_len == tail.len() {
                    eocd_rel = Some(i);
                    break;
                }
            }
        }
        let eocd_pos = eocd_rel.ok_or_else(|| invalid_zip("не найден заголовок central directory"))?;

        let mut entry_count = read_u16(&tail, eocd_pos + 10).unwrap_or(0) as u64;
        let mut cd_size = read_u32(&tail, eocd_pos + 12).unwrap_or(0) as u64;
        let mut cd_offset = read_u32(&tail, eocd_pos + 16).unwrap_or(0) as u64;

        // Check for ZIP64 End of Central Directory locator right before EOCD.
        if eocd_pos >= 20 && read_u32(&tail, eocd_pos - 20) == Some(ZIP64_EOCD_LOCATOR_SIG) {
            let z64_offset = read_u64(&tail, eocd_pos - 12)
                .ok_or_else(|| invalid_zip("повреждён ZIP64 locator"))?;
            if z64_offset.saturating_add(56) <= file_len {
                reader.seek(SeekFrom::Start(z64_offset))?;
                let mut z64 = [0u8; 56];
                reader.read_exact(&mut z64)?;
                if read_u32(&z64, 0) != Some(ZIP64_EOCD_SIG) {
                    return Err(invalid_zip("повреждён ZIP64 EOCD"));
                }
                entry_count = read_u64(&z64, 32)
                    .ok_or_else(|| invalid_zip("нечитаемое число файлов ZIP64"))?;
                cd_size = read_u64(&z64, 40)
                    .ok_or_else(|| invalid_zip("нечитаемый размер CD ZIP64"))?;
                cd_offset = read_u64(&z64, 48)
                    .ok_or_else(|| invalid_zip("нечитаемое смещение CD ZIP64"))?;
            }
        }

        if cd_offset.saturating_add(cd_size) > file_len {
            return Err(invalid_zip("central directory выходит за пределы файла"));
        }
        // Guard against absurdly large central directory allocations.
        if cd_size > 256 * 1024 * 1024 {
            return Err(invalid_zip("слишком большой central directory"));
        }

        reader.seek(SeekFrom::Start(cd_offset))?;
        let mut cd_buf = vec![0u8; cd_size as usize];
        reader.read_exact(&mut cd_buf)?;

        let mut entries = Vec::with_capacity((entry_count as usize).min(100_000));
        let mut pos = 0usize;
        while pos + 46 <= cd_buf.len() {
            if read_u32(&cd_buf, pos) != Some(CD_HEADER_SIG) {
                return Err(invalid_zip("повреждена запись central directory"));
            }
            let method = read_u16(&cd_buf, pos + 10).unwrap_or(0);
            let crc = read_u32(&cd_buf, pos + 16).unwrap_or(0);
            let mut comp_size = read_u32(&cd_buf, pos + 20).unwrap_or(0) as u64;
            let mut uncomp_size = read_u32(&cd_buf, pos + 24).unwrap_or(0) as u64;
            let name_len = read_u16(&cd_buf, pos + 28).unwrap_or(0) as usize;
            let extra_len = read_u16(&cd_buf, pos + 30).unwrap_or(0) as usize;
            let comment_len = read_u16(&cd_buf, pos + 32).unwrap_or(0) as usize;
            let mut local_offset = read_u32(&cd_buf, pos + 42).unwrap_or(0) as u64;

            let name_start = pos + 46;
            let extra_start = name_start + name_len;
            let next_pos = extra_start + extra_len + comment_len;
            if next_pos > cd_buf.len() {
                return Err(invalid_zip("усечённая запись central directory"));
            }

            let raw_name = String::from_utf8_lossy(&cd_buf[name_start..extra_start]);
            let name = normalize_entry_name(&raw_name);

            if (comp_size == 0xFFFF_FFFF
                || uncomp_size == 0xFFFF_FFFF
                || local_offset == 0xFFFF_FFFF)
                && extra_len >= 4
            {
                let mut epos = extra_start;
                let extra_end = extra_start + extra_len;
                while epos + 4 <= extra_end {
                    let field_id = read_u16(&cd_buf, epos).unwrap_or(0);
                    let field_size = read_u16(&cd_buf, epos + 2).unwrap_or(0) as usize;
                    let data_start = epos + 4;
                    let data_end = data_start + field_size;
                    if data_end > extra_end {
                        break;
                    }
                    if field_id == ZIP64_EXTRA_ID {
                        let mut cur = data_start;
                        if uncomp_size == 0xFFFF_FFFF && cur + 8 <= data_end {
                            if let Some(v) = read_u64(&cd_buf, cur) {
                                uncomp_size = v;
                            }
                            cur += 8;
                        }
                        if comp_size == 0xFFFF_FFFF && cur + 8 <= data_end {
                            if let Some(v) = read_u64(&cd_buf, cur) {
                                comp_size = v;
                            }
                            cur += 8;
                        }
                        if local_offset == 0xFFFF_FFFF && cur + 8 <= data_end {
                            if let Some(v) = read_u64(&cd_buf, cur) {
                                local_offset = v;
                            }
                        }
                        break;
                    }
                    epos = data_end;
                }
            }

            let is_dir = name.ends_with('/');
            if !name.is_empty() && !name.contains('\0') {
                entries.push(ZipEntry {
                    name,
                    method,
                    crc32: crc,
                    compressed_size: comp_size,
                    uncompressed_size: uncomp_size,
                    local_header_offset: local_offset,
                    is_dir,
                });
            }
            pos = next_pos;
        }

        Ok(Self { reader, entries })
    }

    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    pub fn read_entry(&mut self, index: usize, max_bytes: u64) -> Result<Vec<u8>, CoreError> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| invalid_zip("индекс записи вне диапазона"))?
            .clone();

        if entry.is_dir {
            return Ok(Vec::new());
        }
        if entry.uncompressed_size > max_bytes {
            return Err(invalid_zip(format!(
                "файл {} превышает допустимый размер ({} > {} байт)",
                entry.name, entry.uncompressed_size, max_bytes
            )));
        }

        self.reader.seek(SeekFrom::Start(entry.local_header_offset))?;
        let mut lfh = [0u8; 30];
        self.reader.read_exact(&mut lfh)?;
        if read_u32(&lfh, 0) != Some(LOCAL_HEADER_SIG) {
            return Err(invalid_zip(format!(
                "повреждён local header для {}",
                entry.name
            )));
        }
        let name_len = read_u16(&lfh, 26).unwrap_or(0) as u64;
        let extra_len = read_u16(&lfh, 28).unwrap_or(0) as u64;
        let data_offset = entry
            .local_header_offset
            .saturating_add(30)
            .saturating_add(name_len)
            .saturating_add(extra_len);
        self.reader.seek(SeekFrom::Start(data_offset))?;

        let limited = (&mut self.reader).take(entry.compressed_size);
        let mut out = Vec::with_capacity((entry.uncompressed_size as usize).min(4 * 1024 * 1024));
        match entry.method {
            0 => {
                limited.take(max_bytes.saturating_add(1)).read_to_end(&mut out)?;
            }
            8 => {
                let decoder = DeflateDecoder::new(limited);
                decoder
                    .take(max_bytes.saturating_add(1))
                    .read_to_end(&mut out)?;
            }
            other => {
                return Err(invalid_zip(format!(
                    "неподдерживаемый метод сжатия {other} для {}",
                    entry.name
                )));
            }
        }

        if out.len() as u64 > max_bytes {
            return Err(invalid_zip(format!(
                "распакованный файл {} превышает допустимый размер",
                entry.name
            )));
        }
        let actual_crc = crc32(&out);
        if entry.crc32 != 0 && actual_crc != entry.crc32 {
            return Err(invalid_zip(format!(
                "ошибка контрольной суммы CRC32 для {}",
                entry.name
            )));
        }

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::html::build_stored_zip;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::{Cursor, Write};

    fn build_deflate_zip(name: &str, data: &[u8]) -> Vec<u8> {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).expect("deflate write");
        let compressed = enc.finish().expect("deflate finish");
        let crc = crc32(data);
        let name_bytes = name.as_bytes();

        let mut out = Vec::new();
        out.extend_from_slice(&LOCAL_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes()); // DEFLATE
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        let cd_offset = out.len() as u32;
        let mut cd = Vec::new();
        cd.extend_from_slice(&CD_HEADER_SIG.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0x0800u16.to_le_bytes());
        cd.extend_from_slice(&8u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(name_bytes);

        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);

        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn reads_stored_and_deflated_entries() {
        let stored = build_stored_zip(&[("a.txt", b"hello"), ("sub/b.bin", &[1, 2, 3, 4])]);
        let mut z = ZipArchive::open(Cursor::new(stored)).expect("open stored");
        assert_eq!(z.entries().len(), 2);
        assert_eq!(z.read_entry(0, 1024).expect("read 0"), b"hello");
        assert_eq!(z.read_entry(1, 1024).expect("read 1"), &[1, 2, 3, 4]);

        let payload = "connectome chatgpt zip test ".repeat(100);
        let deflated = build_deflate_zip("conversations.json", payload.as_bytes());
        let mut zd = ZipArchive::open(Cursor::new(deflated)).expect("open deflated");
        assert_eq!(zd.read_entry(0, 10_000).expect("read deflate"), payload.as_bytes());
    }
}
