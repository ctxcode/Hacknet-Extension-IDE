//! 精简的 .NET (ECMA-335) 程序集读取器：只解析模组分析需要的 PE/CLI 元数据、
//! 特性（CustomAttribute）与 IL 方法体中的字符串/调用信息，不依赖第三方 crate。

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct ParsedAssembly {
    pub assembly_name: String,
    pub assembly_version: String,
    pub assembly_refs: Vec<String>,
    pub types: Vec<TypeInfo>,
}

#[derive(Debug, Clone, Default)]
pub struct TypeInfo {
    pub full_name: String,
    pub name: String,
    pub namespace: String,
    pub base: Option<String>,
    pub attrs: Vec<Attr>,
    pub fields: Vec<MemberInfo>,
    pub properties: Vec<MemberInfo>,
    pub methods: Vec<MethodInfo>,
}

#[derive(Debug, Clone, Default)]
pub struct MemberInfo {
    pub name: String,
    pub type_name: String,
    pub attrs: Vec<Attr>,
    pub const_string: Option<String>,
    pub scanned_strings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MethodInfo {
    pub name: String,
    pub params: Vec<String>,
    pub attrs: Vec<Attr>,
    pub events: Vec<IlEvent>,
}

#[derive(Debug, Clone)]
pub enum IlEvent {
    Str(String),
    Int(i64),
    TypeTok(String),
    Call { name: String, owner: String, ctor: bool },
    StoreField { name: String, owner: String },
}

#[derive(Debug, Clone)]
pub struct Attr {
    /// 完整类型名，例如 `BepInEx.BepInPlugin`
    pub type_name: String,
    /// 去掉 Attribute 后缀的短名，例如 `BepInPlugin`、`Port`
    pub short: String,
    pub fixed: Vec<AttrVal>,
    pub named: Vec<(String, AttrVal)>,
}

#[derive(Debug, Clone)]
pub enum AttrVal {
    Str(String),
    Int(i64),
    Bool(bool),
    Other(String),
}

impl AttrVal {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            AttrVal::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            AttrVal::Int(i) => Some(*i),
            AttrVal::Bool(b) => Some(if *b { 1 } else { 0 }),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// PE / CLI / metadata streams
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Section {
    vaddr: u32,
    vsize: u32,
    raw: u32,
    raw_size: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct TableInfo {
    rows: u32,
    offset: usize,
    row_size: usize,
}

struct RawMeta<'a> {
    data: &'a [u8],
    strings: (usize, usize),
    blobs: (usize, usize),
    us: (usize, usize),
    tables: Vec<TableInfo>,
    str_sz: usize,
    guid_sz: usize,
    blob_sz: usize,
    sections: Vec<Section>,
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn u64_at(data: &[u8], off: usize) -> Option<u64> {
    data.get(off..off + 8).map(|b| {
        u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    })
}

fn rva_to_off(sections: &[Section], rva: u32) -> Option<usize> {
    for s in sections {
        let span = s.vsize.max(s.raw_size);
        if rva >= s.vaddr && rva < s.vaddr.saturating_add(span) {
            let delta = rva - s.vaddr;
            if delta >= s.raw_size {
                return None;
            }
            return Some((s.raw + delta) as usize);
        }
    }
    None
}

fn parse_sections(data: &[u8]) -> Result<(Vec<Section>, usize, usize), String> {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return Err("不是 PE 文件".into());
    }
    let pe = u32_at(data, 0x3C).ok_or("缺少 e_lfanew")? as usize;
    if data.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("缺少 PE 签名".into());
    }
    let coff = pe + 4;
    let num_sec = u16_at(data, coff + 2).ok_or("COFF 头不完整")? as usize;
    let opt_size = u16_at(data, coff + 16).ok_or("COFF 头不完整")? as usize;
    let opt = coff + 20;
    let magic = u16_at(data, opt).ok_or("可选头不完整")?;
    let dd_off = match magic {
        0x10b => opt + 96,
        0x20b => opt + 112,
        _ => return Err(format!("未知的 PE 可选头 magic 0x{magic:x}")),
    };
    let sec_off = opt + opt_size;
    let mut sections = Vec::with_capacity(num_sec);
    for i in 0..num_sec {
        let o = sec_off + i * 40;
        if o + 40 > data.len() {
            break;
        }
        let vsize = u32_at(data, o + 8).unwrap_or(0);
        let vaddr = u32_at(data, o + 12).unwrap_or(0);
        let raw_size = u32_at(data, o + 16).unwrap_or(0);
        let raw = u32_at(data, o + 20).unwrap_or(0);
        sections.push(Section {
            vaddr,
            vsize,
            raw,
            raw_size,
        });
    }
    Ok((sections, dd_off, opt_size))
}

const TABLES: [usize; 45] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44,
];

const CODED_TYPEREF_OR_DEF: &[usize] = &[2, 1, 27];
const CODED_HAS_CONSTANT: &[usize] = &[4, 8, 23];
const CODED_HAS_CUSTOM_ATTR: &[usize] = &[
    6, 4, 1, 2, 8, 9, 10, 0, 14, 23, 20, 17, 26, 27, 32, 35, 38, 39, 40, 42, 44, 43,
];
const CODED_CUSTOM_ATTR_TYPE: &[usize] = &[0, 0, 6, 10, 0, 0, 0, 0];
const CODED_HAS_FIELD_MARSHAL: &[usize] = &[4, 8];
const CODED_HAS_DECL_SECURITY: &[usize] = &[2, 6, 32];
const CODED_MEMBER_REF_PARENT: &[usize] = &[2, 1, 26, 6, 27];
const CODED_HAS_SEMANTICS: &[usize] = &[20, 23];
const CODED_METHOD_DEF_OR_REF: &[usize] = &[6, 10];
const CODED_MEMBER_FORWARDED: &[usize] = &[4, 6];
const CODED_IMPLEMENTATION: &[usize] = &[38, 35, 39];
const CODED_RESOLUTION_SCOPE: &[usize] = &[0, 26, 35, 1];
const CODED_TYPE_OR_METHOD_DEF: &[usize] = &[2, 6];

struct Layout {
    str_sz: usize,
    guid_sz: usize,
    blob_sz: usize,
    rows: Vec<u32>,
}

impl Layout {
    fn idx(&self, table: usize) -> usize {
        if self.rows.get(table).copied().unwrap_or(0) < 0x10000 {
            2
        } else {
            4
        }
    }
    fn coded(&self, tables: &[usize], bits: u8) -> usize {
        let max = tables
            .iter()
            .map(|t| self.rows.get(*t).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let limit = 1u32 << (16 - bits as u32);
        if max < limit {
            2
        } else {
            4
        }
    }
}

fn compute_row_sizes(l: &Layout) -> Vec<usize> {
    let s = l.str_sz;
    let g = l.guid_sz;
    let b = l.blob_sz;
    let mut sizes = vec![0usize; 45];
    sizes[0] = 2 + s + g * 3;
    sizes[1] = l.coded(CODED_RESOLUTION_SCOPE, 2) + s * 2;
    sizes[2] = 4 + s * 2 + l.coded(CODED_TYPEREF_OR_DEF, 2) + l.idx(4) + l.idx(6);
    sizes[3] = l.idx(4);
    sizes[4] = 2 + s + b;
    sizes[5] = l.idx(6);
    sizes[6] = 4 + 2 + 2 + s + b + l.idx(8);
    sizes[7] = l.idx(8);
    sizes[8] = 2 + 2 + s;
    sizes[9] = l.idx(2) + l.coded(CODED_TYPEREF_OR_DEF, 2);
    sizes[10] = l.coded(CODED_MEMBER_REF_PARENT, 3) + s + b;
    sizes[11] = 2 + l.coded(CODED_HAS_CONSTANT, 2) + b;
    sizes[12] = l.coded(CODED_HAS_CUSTOM_ATTR, 5) + l.coded(CODED_CUSTOM_ATTR_TYPE, 3) + b;
    sizes[13] = l.coded(CODED_HAS_FIELD_MARSHAL, 1) + b;
    sizes[14] = 2 + l.coded(CODED_HAS_DECL_SECURITY, 2) + b;
    sizes[15] = 2 + 4 + l.idx(2);
    sizes[16] = 4 + l.idx(4);
    sizes[17] = b;
    sizes[18] = l.idx(2) + l.idx(20);
    sizes[19] = l.idx(20);
    sizes[20] = 2 + s + l.coded(CODED_TYPEREF_OR_DEF, 2);
    sizes[21] = l.idx(2) + l.idx(23);
    sizes[22] = l.idx(23);
    sizes[23] = 2 + s + b;
    sizes[24] = 2 + l.idx(6) + l.coded(CODED_HAS_SEMANTICS, 1);
    sizes[25] = l.idx(2) + l.coded(CODED_METHOD_DEF_OR_REF, 1) * 2;
    sizes[26] = s;
    sizes[27] = b;
    sizes[28] = 2 + l.coded(CODED_MEMBER_FORWARDED, 1) + s + l.idx(26);
    sizes[29] = 4 + l.idx(4);
    sizes[30] = 8;
    sizes[31] = 4;
    sizes[32] = 4 + 8 + 4 + b + s * 2;
    sizes[33] = 4;
    sizes[34] = 12;
    sizes[35] = 8 + 4 + b + s * 2 + b;
    sizes[36] = 4 + l.idx(35);
    sizes[37] = 12 + l.idx(35);
    sizes[38] = 4 + s + b;
    sizes[39] = 4 + 4 + s * 2 + l.coded(CODED_IMPLEMENTATION, 2);
    sizes[40] = 4 + 4 + s + l.coded(CODED_IMPLEMENTATION, 2);
    sizes[41] = l.idx(2) * 2;
    sizes[42] = 2 + 2 + l.coded(CODED_TYPE_OR_METHOD_DEF, 1) + s;
    sizes[43] = l.coded(CODED_METHOD_DEF_OR_REF, 1) + b;
    sizes[44] = l.idx(42) + l.coded(CODED_TYPEREF_OR_DEF, 2);
    sizes
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }
    fn u8(&mut self) -> Result<u8, String> {
        let v = *self.data.get(self.pos).ok_or("越界读取 u8")?;
        self.pos += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let v = u16_at(self.data, self.pos).ok_or("越界读取 u16")?;
        self.pos += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let v = u32_at(self.data, self.pos).ok_or("越界读取 u32")?;
        self.pos += 4;
        Ok(v)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        if self.pos + n > self.data.len() {
            return Err("越界跳过".into());
        }
        self.pos += n;
        Ok(())
    }
    fn read_idx(&mut self, meta: &RawMeta, table: usize) -> Result<u32, String> {
        let sz = if meta.tables.get(table).map(|t| t.rows).unwrap_or(0) < 0x10000 {
            2
        } else {
            4
        };
        if sz == 2 {
            Ok(self.u16()? as u32)
        } else {
            self.u32()
        }
    }
    fn read_coded(
        &mut self,
        meta: &RawMeta,
        tables: &[usize],
        bits: u8,
    ) -> Result<(usize, u32), String> {
        let layout_rows: Vec<u32> = meta.tables.iter().map(|t| t.rows).collect();
        let layout = Layout {
            str_sz: meta.str_sz,
            guid_sz: meta.guid_sz,
            blob_sz: meta.blob_sz,
            rows: layout_rows,
        };
        let sz = layout.coded(tables, bits);
        let raw = if sz == 2 {
            self.u16()? as u32
        } else {
            self.u32()?
        };
        let tag = (raw & ((1u32 << bits) - 1)) as usize;
        let rid = raw >> bits;
        let table = tables.get(tag).copied().unwrap_or(0);
        Ok((table, rid))
    }
}

impl<'a> RawMeta<'a> {
    fn row_offset(&self, table: usize, rid: u32) -> Option<usize> {
        if rid == 0 {
            return None;
        }
        let t = self.tables.get(table)?;
        if rid > t.rows || t.row_size == 0 {
            return None;
        }
        Some(t.offset + (rid as usize - 1) * t.row_size)
    }
    fn read_str(&self, index: u32) -> String {
        let start = self.strings.0 + index as usize;
        let end = (self.strings.0 + self.strings.1).min(self.data.len());
        if start >= end || start >= self.data.len() {
            return String::new();
        }
        let slice = &self.data[start..end];
        let len = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
        String::from_utf8_lossy(&slice[..len]).to_string()
    }
    fn read_blob(&self, index: u32) -> &'a [u8] {
        let base = self.blobs.0;
        let end = (base + self.blobs.1).min(self.data.len());
        let mut c = Cursor::new(self.data, base + index as usize);
        let Ok(len) = read_compressed(&mut c) else {
            return &[];
        };
        let start = c.pos;
        let stop = (start + len as usize).min(end);
        if start >= stop {
            return &[];
        }
        &self.data[start..stop]
    }
    fn read_us(&self, offset: u32) -> String {
        let base = self.us.0;
        let end = (base + self.us.1).min(self.data.len());
        let start0 = base + offset as usize;
        if start0 >= end {
            return String::new();
        }
        let mut c = Cursor::new(self.data, start0);
        let Ok(len) = read_compressed(&mut c) else {
            return String::new();
        };
        let start = c.pos;
        let stop = (start + len as usize).min(end);
        if start >= stop {
            return String::new();
        }
        let mut bytes = &self.data[start..stop];
        // #US 字符串末尾带 1 字节终止符标志
        if bytes.len() % 2 == 1 {
            bytes = &bytes[..bytes.len() - 1];
        }
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    }
}

fn read_compressed(c: &mut Cursor) -> Result<u32, String> {
    let b0 = c.u8()?;
    if b0 & 0x80 == 0 {
        Ok(b0 as u32)
    } else if b0 & 0xC0 == 0x80 {
        let b1 = c.u8()? as u32;
        Ok((((b0 & 0x3F) as u32) << 8) | b1)
    } else if b0 & 0xE0 == 0xC0 {
        let b1 = c.u8()? as u32;
        let b2 = c.u8()? as u32;
        let b3 = c.u8()? as u32;
        Ok((((b0 & 0x1F) as u32) << 24) | (b1 << 16) | (b2 << 8) | b3)
    } else {
        Err("非法压缩整数".into())
    }
}

fn parse_raw_meta(data: &[u8]) -> Result<RawMeta<'_>, String> {
    let (sections, dd_off, _) = parse_sections(data)?;
    let _ = dd_off;
    // CLI 头在数据目录第 14 项
    let pe = u32_at(data, 0x3C).ok_or("缺少 e_lfanew")? as usize;
    let opt = pe + 24;
    let magic = u16_at(data, opt).ok_or("缺少可选头")?;
    let dd = match magic {
        0x10b => opt + 96,
        0x20b => opt + 112,
        _ => return Err("未知可选头".into()),
    };
    let cli_rva = u32_at(data, dd + 14 * 8).ok_or("缺少 CLI 目录")?;
    if cli_rva == 0 {
        return Err("不是 .NET 程序集（无 CLI 头）".into());
    }
    let cli_off = rva_to_off(&sections, cli_rva).ok_or("CLI 头不在任何节中")?;
    let meta_rva = u32_at(data, cli_off + 8).ok_or("CLI 头不完整")?;
    let meta_off = rva_to_off(&sections, meta_rva).ok_or("元数据根不在任何节中")?;
    if data.get(meta_off..meta_off + 4) != Some(b"BSJB") {
        return Err("缺少 BSJB 元数据签名".into());
    }
    let ver_len = u32_at(data, meta_off + 12).ok_or("元数据根不完整")? as usize;
    let mut pos = meta_off + 16 + ver_len;
    let _flags = u16_at(data, pos).ok_or("元数据头不完整")?;
    let num_streams = u16_at(data, pos + 2).ok_or("元数据头不完整")? as usize;
    pos += 4;
    let mut strings = (0usize, 0usize);
    let mut blobs = (0usize, 0usize);
    let mut us = (0usize, 0usize);
    let mut tables_stream = (0usize, 0usize);
    for _ in 0..num_streams {
        let off = u32_at(data, pos).ok_or("流头不完整")? as usize;
        let size = u32_at(data, pos + 4).ok_or("流头不完整")? as usize;
        pos += 8;
        let name_start = pos;
        while pos < data.len() && data[pos] != 0 {
            pos += 1;
        }
        let name = String::from_utf8_lossy(&data[name_start..pos.min(data.len())]).to_string();
        pos = (pos + 1 + 3) & !3;
        let abs = meta_off + off;
        match name.as_str() {
            "#Strings" => strings = (abs, size),
            "#Blob" => blobs = (abs, size),
            "#US" => us = (abs, size),
            "#~" | "#-" => tables_stream = (abs, size),
            _ => {}
        }
    }
    if tables_stream.1 == 0 {
        return Err("缺少 #~ 元数据表".into());
    }
    let tpos = tables_stream.0;
    let heap_sizes = *data.get(tpos + 6).ok_or("表流头不完整")?;
    let valid = u64_at(data, tpos + 8).ok_or("表流头不完整")?;
    let mut p = tpos + 24;
    let mut rows = vec![0u32; 64];
    for t in 0..64 {
        if (valid >> t) & 1 == 1 {
            let Some(c) = u32_at(data, p) else { break };
            rows[t] = c;
            p += 4;
        }
    }
    let str_sz = if heap_sizes & 1 != 0 { 4 } else { 2 };
    let guid_sz = if heap_sizes & 2 != 0 { 4 } else { 2 };
    let blob_sz = if heap_sizes & 4 != 0 { 4 } else { 2 };
    let layout = Layout {
        str_sz,
        guid_sz,
        blob_sz,
        rows: rows.clone(),
    };
    let sizes = compute_row_sizes(&layout);
    let mut tables = vec![TableInfo::default(); 64];
    let mut off = p;
    for t in TABLES {
        let count = rows[t];
        let rs = sizes[t];
        if count > 0 && t < tables.len() {
            tables[t] = TableInfo {
                rows: count,
                offset: off,
                row_size: rs,
            };
            off += count as usize * rs;
        }
    }
    Ok(RawMeta {
        data,
        strings,
        blobs,
        us,
        tables,
        str_sz,
        guid_sz,
        blob_sz,
        sections: sections.clone(),
    })
}

// ---------------------------------------------------------------------------
// 元数据行
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RawTypeDef {
    name: String,
    ns: String,
    extends: (usize, u32),
    field_list: u32,
    method_list: u32,
}

#[derive(Default)]
struct RawTypeRef {
    name: String,
    ns: String,
}

#[derive(Default)]
struct RawField {
    name: String,
    sig: u32,
}

#[derive(Default)]
struct RawMethod {
    rva: u32,
    name: String,
    sig: u32,
}

#[derive(Default)]
struct RawMemberRef {
    class: (usize, u32),
    name: String,
    sig: u32,
}

struct RawCustomAttr {
    parent: (usize, u32),
    ctor: (usize, u32),
    value: u32,
}

#[derive(Default)]
struct RawProperty {
    name: String,
    sig: u32,
}

struct Rows {
    typedefs: Vec<RawTypeDef>,
    typerefs: Vec<RawTypeRef>,
    fields: Vec<RawField>,
    methods: Vec<RawMethod>,
    memberrefs: Vec<RawMemberRef>,
    attrs: Vec<RawCustomAttr>,
    properties: Vec<RawProperty>,
    property_map: HashMap<u32, u32>,
    constants: HashMap<(usize, u32), (u8, u32)>,
    assembly_name: String,
    assembly_version: String,
    assembly_refs: Vec<String>,
}

fn parse_rows(meta: &RawMeta) -> Result<Rows, String> {
    let mut rows = Rows {
        typedefs: Vec::new(),
        typerefs: Vec::new(),
        fields: Vec::new(),
        methods: Vec::new(),
        memberrefs: Vec::new(),
        attrs: Vec::new(),
        properties: Vec::new(),
        property_map: HashMap::new(),
        constants: HashMap::new(),
        assembly_name: String::new(),
        assembly_version: String::new(),
        assembly_refs: Vec::new(),
    };

    let count = |t: usize| meta.tables.get(t).map(|x| x.rows).unwrap_or(0);

    for rid in 1..=count(1) {
        if let Some(off) = meta.row_offset(1, rid) {
            let mut c = Cursor::new(meta.data, off);
            let _scope = c.read_coded(meta, CODED_RESOLUTION_SCOPE, 2)?;
            let name = meta.read_str(c.read_idx(meta, 0).unwrap_or(0));
            let ns = meta.read_str(c.read_idx(meta, 0).unwrap_or(0));
            rows.typerefs.push(RawTypeRef { name, ns });
        }
    }
    for rid in 1..=count(2) {
        if let Some(off) = meta.row_offset(2, rid) {
            let mut c = Cursor::new(meta.data, off);
            let _flags = c.u32()?;
            let name = meta.read_str(c.read_idx(meta, 0)?);
            let ns = meta.read_str(c.read_idx(meta, 0)?);
            let extends = c.read_coded(meta, CODED_TYPEREF_OR_DEF, 2)?;
            let field_list = c.read_idx(meta, 4)?;
            let method_list = c.read_idx(meta, 6)?;
            rows.typedefs.push(RawTypeDef {
                name,
                ns,
                extends,
                field_list,
                method_list,
            });
        }
    }
    for rid in 1..=count(4) {
        if let Some(off) = meta.row_offset(4, rid) {
            let mut c = Cursor::new(meta.data, off);
            let _flags = c.u16()?;
            let name = meta.read_str(c.read_idx(meta, 0)?);
            let sig = c.read_idx(meta, 0)?;
            rows.fields.push(RawField { name, sig });
        }
    }
    for rid in 1..=count(6) {
        if let Some(off) = meta.row_offset(6, rid) {
            let mut c = Cursor::new(meta.data, off);
            let rva = c.u32()?;
            let _impl = c.u16()?;
            let _flags = c.u16()?;
            let name = meta.read_str(c.read_idx(meta, 0)?);
            let sig = c.read_idx(meta, 0)?;
            let _param_list = c.read_idx(meta, 8)?;
            rows.methods.push(RawMethod { rva, name, sig });
        }
    }
    for rid in 1..=count(10) {
        if let Some(off) = meta.row_offset(10, rid) {
            let mut c = Cursor::new(meta.data, off);
            let class = c.read_coded(meta, CODED_MEMBER_REF_PARENT, 3)?;
            let name = meta.read_str(c.read_idx(meta, 0)?);
            let sig = c.read_idx(meta, 0)?;
            rows.memberrefs.push(RawMemberRef { class, name, sig });
        }
    }
    for rid in 1..=count(12) {
        if let Some(off) = meta.row_offset(12, rid) {
            let mut c = Cursor::new(meta.data, off);
            let parent = c.read_coded(meta, CODED_HAS_CUSTOM_ATTR, 5)?;
            let ctor = c.read_coded(meta, CODED_CUSTOM_ATTR_TYPE, 3)?;
            let value = c.read_idx(meta, 0)?;
            rows.attrs.push(RawCustomAttr { parent, ctor, value });
        }
    }
    for rid in 1..=count(21) {
        if let Some(off) = meta.row_offset(21, rid) {
            let mut c = Cursor::new(meta.data, off);
            let parent = c.read_idx(meta, 2)?;
            let prop_start = c.read_idx(meta, 23)?;
            rows.property_map.insert(parent, prop_start);
        }
    }
    for rid in 1..=count(23) {
        if let Some(off) = meta.row_offset(23, rid) {
            let mut c = Cursor::new(meta.data, off);
            let _flags = c.u16()?;
            let name = meta.read_str(c.read_idx(meta, 0)?);
            let sig = c.read_idx(meta, 0)?;
            rows.properties.push(RawProperty { name, sig });
        }
    }
    for rid in 1..=count(11) {
        if let Some(off) = meta.row_offset(11, rid) {
            let mut c = Cursor::new(meta.data, off);
            let value_type = c.u8()?;
            let _pad = c.u8()?;
            let parent = c.read_coded(meta, CODED_HAS_CONSTANT, 2)?;
            let value = c.read_idx(meta, 0)?;
            rows.constants.insert(parent, (value_type, value));
        }
    }
    if count(32) > 0 {
        if let Some(off) = meta.row_offset(32, 1) {
            let mut c = Cursor::new(meta.data, off);
            let _hash = c.u32()?;
            let major = c.u16()?;
            let minor = c.u16()?;
            let build = c.u16()?;
            let rev = c.u16()?;
            let _flags = c.u32()?;
            let _pk = c.read_idx(meta, 0)?;
            rows.assembly_name = meta.read_str(c.read_idx(meta, 0)?);
            let _culture = c.read_idx(meta, 0)?;
            rows.assembly_version = format!("{major}.{minor}.{build}.{rev}");
        }
    }
    for rid in 1..=count(35) {
        if let Some(off) = meta.row_offset(35, rid) {
            let mut c = Cursor::new(meta.data, off);
            let _major = c.u16()?;
            let _minor = c.u16()?;
            let _build = c.u16()?;
            let _rev = c.u16()?;
            let _flags = c.u32()?;
            let _pk = c.read_idx(meta, 0)?;
            let name = meta.read_str(c.read_idx(meta, 0).unwrap_or(0));
            rows.assembly_refs.push(name);
        }
    }
    Ok(rows)
}

#[derive(Clone, Debug, Default)]
struct SigType {
    elem: u8,
    display: String,
    full: String,
}

struct SigNames<'a> {
    td: &'a [RawTypeDef],
    tr: &'a [RawTypeRef],
}

fn row1<T>(v: &[T], rid: u32) -> Option<&T> {
    if rid == 0 {
        None
    } else {
        v.get((rid - 1) as usize)
    }
}

impl<'a> SigNames<'a> {
    fn typename_or_ref(&self, table: usize, rid: u32) -> String {
        match table {
            2 => row1(self.td, rid).map(|t| {
                if t.ns.is_empty() {
                    t.name.clone()
                } else {
                    format!("{}.{}", t.ns, t.name)
                }
            }),
            1 => row1(self.tr, rid).map(|t| {
                if t.ns.is_empty() {
                    t.name.clone()
                } else {
                    format!("{}.{}", t.ns, t.name)
                }
            }),
            _ => None,
        }
        .unwrap_or_default()
    }
}

fn primitive_sig(elem: u8) -> Option<SigType> {
    let (display, full) = match elem {
        0x01 => ("void", "System.Void"),
        0x02 => ("Boolean", "System.Boolean"),
        0x03 => ("Char", "System.Char"),
        0x04 => ("SByte", "System.SByte"),
        0x05 => ("Byte", "System.Byte"),
        0x06 => ("Int16", "System.Int16"),
        0x07 => ("UInt16", "System.UInt16"),
        0x08 => ("Int32", "System.Int32"),
        0x09 => ("UInt32", "System.UInt32"),
        0x0A => ("Int64", "System.Int64"),
        0x0B => ("UInt64", "System.UInt64"),
        0x0C => ("Single", "System.Single"),
        0x0D => ("Double", "System.Double"),
        0x0E => ("String", "System.String"),
        0x16 => ("TypedReference", "System.TypedReference"),
        0x18 => ("IntPtr", "System.IntPtr"),
        0x19 => ("UIntPtr", "System.UIntPtr"),
        0x1C => ("Object", "System.Object"),
        _ => return None,
    };
    Some(SigType {
        elem,
        display: display.into(),
        full: full.into(),
    })
}

fn decode_sig_type(
    c: &mut Cursor,
    meta: &RawMeta,
    names: &SigNames,
    depth: usize,
) -> Result<SigType, String> {
    if depth > 12 {
        return Err("类型签名嵌套过深".into());
    }
    let elem = c.u8()?;
    if let Some(p) = primitive_sig(elem) {
        return Ok(p);
    }
    match elem {
        0x0F => {
            let mut inner = decode_sig_type(c, meta, names, depth + 1)?;
            inner.display = format!("{}*", inner.display);
            Ok(inner)
        }
        0x10 => {
            let mut inner = decode_sig_type(c, meta, names, depth + 1)?;
            inner.display = format!("ref {}", inner.display);
            Ok(inner)
        }
        0x1D => {
            let mut inner = decode_sig_type(c, meta, names, depth + 1)?;
            inner.display = format!("{}[]", inner.display);
            Ok(inner)
        }
        0x14 => {
            let inner = decode_sig_type(c, meta, names, depth + 1)?;
            let rank = read_compressed(c)?;
            let num_sizes = read_compressed(c)?;
            for _ in 0..num_sizes {
                read_compressed(c)?;
            }
            let num_lo = read_compressed(c)?;
            for _ in 0..num_lo {
                read_compressed(c)?;
            }
            let commas: String = std::iter::repeat(',').take(rank.saturating_sub(1) as usize).collect();
            let mut out = inner.clone();
            out.display = format!("{}[,{}]", inner.display, commas);
            Ok(out)
        }
        0x45 => decode_sig_type(c, meta, names, depth + 1),
        0x1F | 0x20 => {
            let _tok = read_compressed(c)?;
            decode_sig_type(c, meta, names, depth + 1)
        }
        0x13 | 0x1E => {
            let _idx = read_compressed(c)?;
            Ok(SigType {
                elem,
                display: "T".into(),
                full: "T".into(),
            })
        }
        0x11 | 0x12 => {
            let tok = read_compressed(c)?;
            let tag = (tok & 3) as usize;
            let rid = tok >> 2;
            let table = [2usize, 1, 27][tag.min(2)];
            let full = match table {
                2 | 1 => names.typename_or_ref(table, rid),
                27 => {
                    let blob = meta.read_blob(rid);
                    let mut sc = Cursor::new(blob, 0);
                    decode_sig_type(&mut sc, meta, names, depth + 1)
                        .map(|t| t.full)
                        .unwrap_or_default()
                }
                _ => String::new(),
            };
            let display = full.rsplit('.').next().unwrap_or(&full).to_string();
            Ok(SigType { elem, display, full })
        }
        0x15 => {
            let _k = c.u8()?;
            let tok = read_compressed(c)?;
            let tag = (tok & 3) as usize;
            let rid = tok >> 2;
            let base = names.typename_or_ref([2usize, 1, 27][tag.min(2)], rid);
            let n = read_compressed(c)?;
            let mut args = Vec::new();
            for _ in 0..n {
                args.push(decode_sig_type(c, meta, names, depth + 1)?.display);
            }
            Ok(SigType {
                elem,
                display: format!("{}<{}>", base.rsplit('.').next().unwrap_or(&base), args.join(", ")),
                full: base,
            })
        }
        0x1B => {
            // fnptr: 跳过完整方法签名
            let _ = parse_method_sig_cursor(c, meta, names, depth + 1);
            Ok(SigType {
                elem,
                display: "fnptr".into(),
                full: String::new(),
            })
        }
        _ => Ok(SigType {
            elem,
            display: format!("0x{elem:02x}"),
            full: String::new(),
        }),
    }
}

fn parse_method_sig_cursor(
    c: &mut Cursor,
    meta: &RawMeta,
    names: &SigNames,
    depth: usize,
) -> Result<Vec<SigType>, String> {
    let cc = c.u8()?;
    if cc & 0x10 != 0 {
        read_compressed(c)?;
    }
    let count = read_compressed(c)?;
    let mut params = Vec::new();
    if cc & 0x20 != 0 {
        let _ret = decode_sig_type(c, meta, names, depth + 1)?;
    }
    for _ in 0..count {
        params.push(decode_sig_type(c, meta, names, depth + 1)?);
    }
    Ok(params)
}

fn parse_method_sig(meta: &RawMeta, names: &SigNames, blob: &[u8]) -> Vec<SigType> {
    let mut c = Cursor::new(blob, 0);
    parse_method_sig_cursor(&mut c, meta, names, 0).unwrap_or_default()
}

fn parse_field_sig(meta: &RawMeta, names: &SigNames, blob: &[u8]) -> SigType {
    let mut c = Cursor::new(blob, 0);
    let _cc = c.u8();
    decode_sig_type(&mut c, meta, names, 0).unwrap_or_default()
}

fn parse_property_sig(meta: &RawMeta, names: &SigNames, blob: &[u8]) -> SigType {
    let mut c = Cursor::new(blob, 0);
    let _cc = c.u8();
    let _count = read_compressed(&mut c);
    decode_sig_type(&mut c, meta, names, 0).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 特性值解码
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum ValKind {
    Str,
    Bool,
    I32,
    I16,
    U8,
    TypeName,
    Enum,
    Other,
}

fn sig_val_kind(t: &SigType) -> ValKind {
    match t.full.as_str() {
        "System.String" => ValKind::Str,
        "System.Boolean" => ValKind::Bool,
        "System.Int32" | "System.UInt32" => ValKind::I32,
        "System.Int16" | "System.UInt16" => ValKind::I16,
        "System.Byte" | "System.SByte" => ValKind::U8,
        "System.Type" => ValKind::TypeName,
        _ => {
            if t.elem == 0x11 || t.elem == 0x12 {
                ValKind::Enum
            } else {
                ValKind::Other
            }
        }
    }
}

fn read_ser_string(c: &mut Cursor) -> Result<Option<String>, String> {
    let len = read_compressed(c)?;
    if len == 0xFF {
        return Ok(None);
    }
    let start = c.pos;
    c.skip(len as usize)?;
    Ok(Some(String::from_utf8_lossy(&c.data[start..c.pos]).to_string()))
}

fn read_fixed_val(c: &mut Cursor, kind: ValKind) -> Result<AttrVal, String> {
    match kind {
        ValKind::Str => Ok(AttrVal::Str(read_ser_string(c)?.unwrap_or_default())),
        ValKind::Bool => Ok(AttrVal::Bool(c.u8()? != 0)),
        ValKind::I32 => Ok(AttrVal::Int(c.u32()? as i32 as i64)),
        ValKind::I16 => Ok(AttrVal::Int(c.u16()? as i16 as i64)),
        ValKind::U8 => Ok(AttrVal::Int(c.u8()? as i64)),
        ValKind::TypeName => Ok(AttrVal::Str(read_ser_string(c)?.unwrap_or_default())),
        ValKind::Enum => Ok(AttrVal::Int(c.u32()? as i32 as i64)),
        ValKind::Other => {
            let v = c.u32().unwrap_or(0);
            Ok(AttrVal::Other(format!("0x{v:x}")))
        }
    }
}

fn read_named_val(c: &mut Cursor, elem: u8) -> Result<AttrVal, String> {
    match elem {
        0x50 => Ok(AttrVal::Str(read_ser_string(c)?.unwrap_or_default())),
        0x51 => {
            // boxed object：下一个字节是实际类型，再读值
            let inner = c.u8()?;
            read_named_val(c, inner)
        }
        0x11 | 0x12 => {
            let _enum_name = read_ser_string(c)?;
            Ok(AttrVal::Int(c.u32()? as i32 as i64))
        }
        0x0E => Ok(AttrVal::Str(read_ser_string(c)?.unwrap_or_default())),
        0x02 => Ok(AttrVal::Bool(c.u8()? != 0)),
        0x04 | 0x05 => Ok(AttrVal::Int(c.u8()? as i64)),
        0x06 | 0x07 => Ok(AttrVal::Int(c.u16()? as i16 as i64)),
        0x08 | 0x09 => Ok(AttrVal::Int(c.u32()? as i32 as i64)),
        0x0A | 0x0B => {
            let lo = c.u32()?;
            let _hi = c.u32()?;
            Ok(AttrVal::Int(lo as i32 as i64))
        }
        0x0C => {
            let lo = c.u16()?;
            let _hi = c.u16()?;
            Ok(AttrVal::Other(format!("{lo}")))
        }
        0x0D => {
            let lo = c.u32()?;
            let _hi = c.u32()?;
            Ok(AttrVal::Other(format!("{lo}")))
        }
        _ => Err(format!("不支持的命名参数类型 0x{elem:02x}")),
    }
}

fn decode_attr_blob(
    meta: &RawMeta,
    names: &SigNames,
    ctor_sig: u32,
    value_idx: u32,
) -> (Vec<AttrVal>, Vec<(String, AttrVal)>) {
    let blob = meta.read_blob(value_idx);
    if blob.len() < 2 {
        return (vec![], vec![]);
    }
    let mut c = Cursor::new(blob, 0);
    if c.u16().unwrap_or(0) != 1 {
        return (vec![], vec![]);
    }
    let params = parse_method_sig(meta, names, meta.read_blob(ctor_sig));
    let mut fixed = Vec::with_capacity(params.len());
    for p in &params {
        let kind = sig_val_kind(p);
        match read_fixed_val(&mut c, kind) {
            Ok(v) => fixed.push(v),
            Err(_) => return (fixed, vec![]),
        }
    }
    let mut named = Vec::new();
    let Some(num_named) = u16_at(blob, c.pos) else {
        return (fixed, named);
    };
    c.pos += 2;
    for _ in 0..num_named {
        let Ok(_kind) = c.u8() else { break };
        let Ok(elem) = c.u8() else { break };
        let Ok(Some(name)) = read_ser_string(&mut c) else {
            break;
        };
        match read_named_val(&mut c, elem) {
            Ok(v) => named.push((name, v)),
            Err(_) => break,
        }
    }
    (fixed, named)
}

// ---------------------------------------------------------------------------
// IL 方法体扫描
// ---------------------------------------------------------------------------

struct IlCtx<'a> {
    method_owner: &'a HashMap<u32, u32>,
    field_owner: &'a HashMap<u32, u32>,
}

fn il_operand_len(op: u8) -> usize {
    match op {
        0x0E..=0x13 => 1,
        0x1F => 1,
        0x20 | 0x22 | 0x27..=0x29 | 0x38..=0x44 => 4,
        0x21 | 0x23 => 8,
        0x2B..=0x37 => 1,
        0x6F..=0x75 | 0x79 | 0x7B..=0x81 | 0x8C | 0x8D | 0x8F | 0xC2 | 0xC6 | 0xD0 => 4,
        0xA3..=0xA5 => 4,
        _ => 0,
    }
}

fn il_two_byte_len(op2: u8) -> usize {
    match op2 {
        0x06 | 0x07 | 0x15 | 0x16 | 0x1C => 4,
        0x09..=0x0E => 2,
        0x12 | 0x19 => 1,
        _ => 0,
    }
}

fn scan_method_il(
    meta: &RawMeta,
    rows: &Rows,
    names: &SigNames,
    ctx: &IlCtx,
    rva: u32,
) -> Vec<IlEvent> {
    let mut events = Vec::new();
    let Some(off) = rva_to_off(&meta.sections, rva) else {
        return events;
    };
    let data = meta.data;
    if off >= data.len() {
        return events;
    }
    let first = data[off];
    let (code_start, code_end) = if first & 3 == 2 {
        let size = (first >> 2) as usize;
        (off + 1, (off + 1 + size).min(data.len()))
    } else {
        if off + 12 > data.len() {
            return events;
        }
        let flags_size = u16_at(data, off).unwrap_or(0) as usize;
        let header_words = (flags_size >> 12) & 0xF;
        let code_size = u32_at(data, off + 4).unwrap_or(0) as usize;
        let start = off + header_words.max(3) * 4;
        (start, (start + code_size).min(data.len()))
    };

    let resolve_method = |token: u32| -> (String, String, bool) {
        let table = (token >> 24) as u32;
        let rid = token & 0x00FF_FFFF;
        if table == 0x06 {
            if let Some(m) = row1(&rows.methods, rid) {
                let owner = ctx
                    .method_owner
                    .get(&rid)
                    .and_then(|t| {
                        rows.typedefs.get(*t as usize - 1).map(|td| {
                            if td.ns.is_empty() {
                                td.name.clone()
                            } else {
                                format!("{}.{}", td.ns, td.name)
                            }
                        })
                    })
                    .unwrap_or_default();
                return (m.name.clone(), owner, m.name == ".ctor");
            }
        } else if table == 0x0A {
            if let Some(m) = row1(&rows.memberrefs, rid) {
                let owner = names.typename_or_ref(m.class.0, m.class.1);
                return (m.name.clone(), owner, m.name == ".ctor");
            }
        }
        (String::new(), String::new(), false)
    };
    let resolve_field = |token: u32| -> (String, String) {
        let table = (token >> 24) as u32;
        let rid = token & 0x00FF_FFFF;
        if table == 0x04 {
            if let Some(f) = row1(&rows.fields, rid) {
                let owner = ctx
                    .field_owner
                    .get(&rid)
                    .and_then(|t| {
                        rows.typedefs.get(*t as usize - 1).map(|td| {
                            if td.ns.is_empty() {
                                td.name.clone()
                            } else {
                                format!("{}.{}", td.ns, td.name)
                            }
                        })
                    })
                    .unwrap_or_default();
                return (f.name.clone(), owner);
            }
        } else if table == 0x0A {
            if let Some(m) = row1(&rows.memberrefs, rid) {
                return (m.name.clone(), names.typename_or_ref(m.class.0, m.class.1));
            }
        }
        (String::new(), String::new())
    };

    let mut p = code_start;
    let mut guard = 0usize;
    while p < code_end && guard < 20000 {
        guard += 1;
        let op = data[p];
        p += 1;
        match op {
            0x72 => {
                if p + 4 > code_end {
                    break;
                }
                let tok = u32_at(data, p).unwrap_or(0);
                p += 4;
                if (tok >> 24) == 0x70 {
                    let s = meta.read_us(tok & 0x00FF_FFFF);
                    if !s.is_empty() {
                        events.push(IlEvent::Str(s));
                    }
                }
            }
            0x20 => {
                if p + 4 > code_end {
                    break;
                }
                let v = u32_at(data, p).unwrap_or(0) as i32;
                p += 4;
                events.push(IlEvent::Int(v as i64));
            }
            0x1F => {
                if p >= code_end {
                    break;
                }
                let v = data[p] as i8;
                p += 1;
                events.push(IlEvent::Int(v as i64));
            }
            0x15 => events.push(IlEvent::Int(-1)),
            0x16..=0x1E => events.push(IlEvent::Int(op as i64 - 0x16 - 1)),
            0x28 | 0x6F | 0x73 => {
                if p + 4 > code_end {
                    break;
                }
                let tok = u32_at(data, p).unwrap_or(0);
                p += 4;
                let (name, owner, ctor) = resolve_method(tok);
                if !name.is_empty() {
                    if op == 0x73 && !ctor {
                        // newobj 目标必然是构造器（这里防御异常元数据）
                    }
                    events.push(IlEvent::Call {
                        name,
                        owner,
                        ctor: op == 0x73 || ctor,
                    });
                }
            }
            0x7E | 0x80 => {
                if p + 4 > code_end {
                    break;
                }
                let tok = u32_at(data, p).unwrap_or(0);
                p += 4;
                if op == 0x80 {
                    let (name, owner) = resolve_field(tok);
                    if !name.is_empty() {
                        events.push(IlEvent::StoreField { name, owner });
                    }
                }
            }
            0xD0 => {
                if p + 4 > code_end {
                    break;
                }
                let tok = u32_at(data, p).unwrap_or(0);
                p += 4;
                let table = tok >> 24;
                let rid = tok & 0x00FF_FFFF;
                if table == 0x02 {
                    if let Some(td) = row1(&rows.typedefs, rid) {
                        let full = if td.ns.is_empty() {
                            td.name.clone()
                        } else {
                            format!("{}.{}", td.ns, td.name)
                        };
                        events.push(IlEvent::TypeTok(full));
                    }
                } else if table == 0x01 {
                    if let Some(tr) = row1(&rows.typerefs, rid) {
                        let full = if tr.ns.is_empty() {
                            tr.name.clone()
                        } else {
                            format!("{}.{}", tr.ns, tr.name)
                        };
                        events.push(IlEvent::TypeTok(full));
                    }
                }
            }
            0x45 => {
                if p + 4 > code_end {
                    break;
                }
                let n = u32_at(data, p).unwrap_or(0) as usize;
                p += 4 + n * 4;
            }
            0xFE => {
                if p >= code_end {
                    break;
                }
                let op2 = data[p];
                p += 1;
                p += il_two_byte_len(op2);
            }
            _ => {
                let extra = il_operand_len(op);
                if extra == 0 && !matches!(op, 0x00..=0x0D | 0x14..=0x1E | 0x25 | 0x26 | 0x2A | 0x46..=0x6E | 0x76 | 0x7A | 0x82..=0x8B | 0x8E | 0x90..=0xA2 | 0xA6..=0xC1 | 0xC3 | 0xD1..=0xE0) {
                    // 未知操作码：保守停止，避免把数据误当指令
                    break;
                }
                p += extra;
            }
        }
    }
    events
}

// ---------------------------------------------------------------------------
// 入口：解析程序集
// ---------------------------------------------------------------------------

pub fn parse(data: &[u8]) -> Result<ParsedAssembly, String> {
    let meta = parse_raw_meta(data)?;
    let rows = parse_rows(&meta)?;
    let names = SigNames {
        td: &rows.typedefs,
        tr: &rows.typerefs,
    };

    let td_count = rows.typedefs.len();
    let field_ranges = compute_ranges(&rows.typedefs.iter().map(|t| t.field_list).collect::<Vec<_>>(), rows.fields.len());
    let method_ranges = compute_ranges(&rows.typedefs.iter().map(|t| t.method_list).collect::<Vec<_>>(), rows.methods.len());
    let mut prop_ranges = vec![(0usize, 0usize); td_count];
    {
        let mut starts: Vec<(u32, u32)> = rows.property_map.iter().map(|(k, v)| (*k, *v)).collect();
        starts.sort_by_key(|x| x.0);
        for (i, (parent, start)) in starts.iter().enumerate() {
            let end = starts
                .get(i + 1)
                .map(|(_, s)| (*s as usize).saturating_sub(1))
                .unwrap_or(rows.properties.len());
            let start_idx = (*start as usize).saturating_sub(1);
            if (*parent as usize) >= 1 && (*parent as usize) <= td_count {
                prop_ranges[*parent as usize - 1] = (start_idx, end.min(rows.properties.len()));
            }
        }
    }

    let mut method_owner: HashMap<u32, u32> = HashMap::new();
    for (i, (s, e)) in method_ranges.iter().enumerate() {
        for rid in *s..*e {
            method_owner.insert(rid as u32 + 1, i as u32 + 1);
        }
    }
    let mut field_owner: HashMap<u32, u32> = HashMap::new();
    for (i, (s, e)) in field_ranges.iter().enumerate() {
        for rid in *s..*e {
            field_owner.insert(rid as u32 + 1, i as u32 + 1);
        }
    }
    let il_ctx = IlCtx {
        method_owner: &method_owner,
        field_owner: &field_owner,
    };

    // 解析所有 CustomAttribute，按 parent 归组
    let mut attr_map: HashMap<(usize, u32), Vec<Attr>> = HashMap::new();
    for raw in &rows.attrs {
        let Some((type_name, ctor_sig)) = attr_ctor_info(&meta, &rows, &names, raw.ctor) else {
            continue;
        };
        let short = type_name
            .rsplit('.')
            .next()
            .unwrap_or(&type_name)
            .trim_end_matches("Attribute")
            .to_string();
        let (fixed, named) = decode_attr_blob(&meta, &names, ctor_sig, raw.value);
        attr_map.entry(raw.parent).or_default().push(Attr {
            type_name,
            short,
            fixed,
            named,
        });
    }

    // 常量字符串辅助
    let const_string = |parent_table: usize, rid: u32| -> Option<String> {
        let (ty, value_idx) = rows.constants.get(&(parent_table, rid))?;
        if *ty != 0x0E {
            return None;
        }
        let blob = meta.read_blob(*value_idx);
        if blob.is_empty() {
            return None;
        }
        let units: Vec<u16> = blob
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = String::from_utf16_lossy(&units);
        Some(s.trim_end_matches('\0').to_string())
    };

    let mut types = Vec::with_capacity(td_count);
    for (i, td) in rows.typedefs.iter().enumerate() {
        let rid = i as u32 + 1;
        let full_name = if td.ns.is_empty() {
            td.name.clone()
        } else {
            format!("{}.{}", td.ns, td.name)
        };
        if td.name == "<Module>" && td.ns.is_empty() {
            continue;
        }
        let base = match td.extends.0 {
            2 | 1 => {
                let n = names.typename_or_ref(td.extends.0, td.extends.1);
                if n.is_empty() {
                    None
                } else {
                    Some(n)
                }
            }
            27 => {
                let blob = meta.read_blob(td.extends.1);
                let mut c = Cursor::new(blob, 0);
                decode_sig_type(&mut c, &meta, &names, 0)
                    .ok()
                    .map(|t| t.full)
                    .filter(|s| !s.is_empty())
            }
            _ => None,
        };

        let mut fields = Vec::new();
        let (fs, fe) = field_ranges[i];
        for fi in fs..fe {
            let Some(f) = rows.fields.get(fi) else { continue };
            let fid = fi as u32 + 1;
            let sig = parse_field_sig(&meta, &names, meta.read_blob(f.sig));
            let attrs = attr_map.remove(&(4, fid)).unwrap_or_default();
            fields.push(MemberInfo {
                name: f.name.clone(),
                type_name: sig.display,
                attrs,
                const_string: const_string(4, fid),
                scanned_strings: Vec::new(),
            });
        }

        let mut properties = Vec::new();
        let (ps, pe) = prop_ranges[i];
        for pi in ps..pe {
            let Some(pr) = rows.properties.get(pi) else { continue };
            let pid = pi as u32 + 1;
            let sig = parse_property_sig(&meta, &names, meta.read_blob(pr.sig));
            let attrs = attr_map.remove(&(23, pid)).unwrap_or_default();
            properties.push(MemberInfo {
                name: pr.name.clone(),
                type_name: sig.display,
                attrs,
                const_string: const_string(23, pid),
                scanned_strings: Vec::new(),
            });
        }

        let mut methods = Vec::new();
        let (ms, me) = method_ranges[i];
        for mi in ms..me {
            let Some(m) = rows.methods.get(mi) else { continue };
            let mid = mi as u32 + 1;
            let params = parse_method_sig(&meta, &names, meta.read_blob(m.sig))
                .into_iter()
                .map(|p| p.display)
                .collect::<Vec<_>>();
            let attrs = attr_map.remove(&(6, mid)).unwrap_or_default();
            let events = if m.rva != 0 {
                scan_method_il(&meta, &rows, &names, &il_ctx, m.rva)
            } else {
                Vec::new()
            };
            methods.push(MethodInfo {
                name: m.name.clone(),
                params,
                attrs,
                events,
            });
        }

        let attrs = attr_map.remove(&(2, rid)).unwrap_or_default();
        types.push(TypeInfo {
            full_name,
            name: td.name.clone(),
            namespace: td.ns.clone(),
            base,
            attrs,
            fields,
            properties,
            methods,
        });
    }

    Ok(ParsedAssembly {
        assembly_name: rows.assembly_name,
        assembly_version: rows.assembly_version,
        assembly_refs: rows.assembly_refs,
        types,
    })
}

/// 给定有序的 list 起点（1-based），计算每个 TypeDef 拥有的 [start0, end0) 索引范围。
fn compute_ranges(starts: &[u32], total: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(0usize, 0usize); starts.len()];
    for i in 0..starts.len() {
        let start = (starts[i] as usize).saturating_sub(1);
        let end = if i + 1 < starts.len() && starts[i + 1] > 0 {
            (starts[i + 1] as usize).saturating_sub(1)
        } else {
            total
        };
        let start = start.min(total);
        let end = end.min(total).max(start);
        out[i] = (start, end);
    }
    out
}

fn attr_ctor_info(
    meta: &RawMeta,
    rows: &Rows,
    names: &SigNames,
    ctor: (usize, u32),
) -> Option<(String, u32)> {
    match ctor.0 {
        6 => {
            let m = row1(&rows.methods, ctor.1)?;
            // 查找所属 TypeDef
            let mut owner = String::new();
            for (i, td) in rows.typedefs.iter().enumerate() {
                let start = td.method_list.max(1);
                let end = rows
                    .typedefs
                    .get(i + 1)
                    .map(|n| n.method_list)
                    .unwrap_or(rows.methods.len() as u32 + 1);
                if ctor.1 >= start && ctor.1 < end {
                    owner = if td.ns.is_empty() {
                        td.name.clone()
                    } else {
                        format!("{}.{}", td.ns, td.name)
                    };
                    break;
                }
            }
            if owner.is_empty() {
                return None;
            }
            Some((owner, m.sig))
        }
        10 => {
            let m = row1(&rows.memberrefs, ctor.1)?;
            let owner = match m.class.0 {
                2 | 1 => names.typename_or_ref(m.class.0, m.class.1),
                27 => {
                    let blob = meta.read_blob(m.class.1);
                    let mut c = Cursor::new(blob, 0);
                    decode_sig_type(&mut c, meta, names, 0)
                        .ok()
                        .map(|t| t.full)
                        .unwrap_or_default()
                }
                _ => String::new(),
            };
            if owner.is_empty() {
                return None;
            }
            Some((owner, m.sig))
        }
        _ => None,
    }
}
