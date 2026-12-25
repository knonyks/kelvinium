// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/sprint_layout/sprint_layout_parser.h and sprint_layout_parser.cpp: the binary
// reading helpers, ParseBoard, ParseMacroFile, parseFileStart, parseBoardHeader, parseObjectsList, parseGroups,
// parsePoints, parseObject and parseTrailer.

const MAX_OBJECTS: u32 = 1_000_000;
const MAX_GROUPS: u32 = 100_000;
const MAX_CHILDREN: u32 = 10_000;
const MAX_POINTS: u32 = 1_000_000;
const MAX_BOARDS: u32 = 100;
const MAX_STRING: u32 = 100_000;
const MAGIC: [u8; 3] = [0x33, 0xAA, 0xFF];
const NEWEST_VERSION: u8 = 6;

type R<T> = Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectType {
    Segment,
    ThtPad,
    OutlineText,
    Poly,
    Circle,
    Line,
    StrokeText,
    SmdPad,
}

pub const LAYER_C1: u8 = 1;
pub const LAYER_S1: u8 = 2;
pub const LAYER_C2: u8 = 3;
pub const LAYER_S2: u8 = 4;
pub const LAYER_I1: u8 = 5;
pub const LAYER_I2: u8 = 6;
pub const LAYER_O: u8 = 7;

#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug)]
pub struct ComponentData {
    pub rotation: f64,
    pub package: Vec<u8>,
    pub comment: Vec<u8>,
}

#[derive(Debug)]
pub struct Object {
    pub kind: ObjectType,
    pub x: f32,
    pub y: f32,
    pub outer: f32,
    pub inner: f32,
    pub line_width: i32,
    pub layer: u8,
    pub tht_shape: u8,
    pub component_id: u16,
    pub start_angle: i32,
    pub filled: bool,
    pub clearance: i32,
    pub mirror_v: bool,
    pub mirror_h: bool,
    pub keepout: bool,
    pub rotation: i32,
    pub plated: bool,
    pub soldermask: bool,
    pub text: Vec<u8>,
    pub identifier: Vec<u8>,
    pub groups: Vec<u32>,
    pub points: Vec<Point>,
    pub text_children: Vec<Object>,
    pub component: Option<ComponentData>,
}

#[derive(Debug, Default)]
pub struct BoardData {
    pub size_x: u32,
    pub size_y: u32,
    pub ground_plane: [bool; 7],
    pub is_multilayer: bool,
    pub objects: Vec<Object>,
}

#[derive(Debug)]
pub struct FileData {
    pub version: u8,
    pub boards: Vec<BoardData>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    version: u8,
}

fn object_type(value: u8) -> R<ObjectType> {
    Ok(match value {
        1 => ObjectType::Segment,
        2 => ObjectType::ThtPad,
        3 => ObjectType::OutlineText,
        4 => ObjectType::Poly,
        5 => ObjectType::Circle,
        6 => ObjectType::Line,
        7 => ObjectType::StrokeText,
        8 => ObjectType::SmdPad,
        _ => return Err(format!("Unknown object type {value} in Sprint Layout file")),
    })
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> R<&'a [u8]> {
        let end = self.pos.checked_add(count).filter(|&end| end <= self.bytes.len());
        let end = end.ok_or("Unexpected end of Sprint Layout file")?;
        let taken = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> R<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("take returns the asked length"))
    }

    fn skip(&mut self, count: usize) -> R<()> {
        self.take(count).map(|_| ())
    }

    fn read_u8(&mut self) -> R<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn read_flag(&mut self) -> R<bool> {
        Ok(self.read_u8()? != 0)
    }

    fn read_u16(&mut self) -> R<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn read_i16(&mut self) -> R<i16> {
        self.array().map(i16::from_le_bytes)
    }

    fn read_u32(&mut self) -> R<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn read_i32(&mut self) -> R<i32> {
        self.array().map(i32::from_le_bytes)
    }

    fn read_unsigned(&mut self) -> R<u32> {
        if self.version >= 3 { self.read_u32() } else { self.read_u16().map(u32::from) }
    }

    fn read_signed(&mut self) -> R<i32> {
        if self.version >= 3 { self.read_i32() } else { self.read_i16().map(i32::from) }
    }

    fn read_coord(&mut self) -> R<f32> {
        match self.version {
            5.. => self.array().map(f32::from_le_bytes),
            3..=4 => self.read_i32().map(|value| value as f32),
            _ => self.read_i16().map(f32::from),
        }
    }

    fn read_fixed_string(&mut self, max_len: usize) -> R<Vec<u8>> {
        let len = usize::from(self.read_u8()?).min(max_len);
        Ok(self.take(max_len)?[..len].to_vec())
    }

    fn read_var_string(&mut self) -> R<Vec<u8>> {
        let len = self.read_u32()?;
        if len > MAX_STRING {
            return Err("Invalid string length in Sprint Layout file".into());
        }
        Ok(self.take(len as usize)?.to_vec())
    }

    fn read_count(&mut self, limit: u32, too_many: &str) -> R<u32> {
        let count = self.read_unsigned()?;
        if count > limit { Err(too_many.into()) } else { Ok(count) }
    }

    fn parse_board_header(&mut self) -> R<BoardData> {
        let mut board = BoardData::default();
        if self.version >= 3 {
            self.read_fixed_string(30)?;
            self.skip(4)?;
        }
        board.size_x = self.read_u32()?;
        board.size_y = self.read_u32()?;
        if self.version < 3 {
            return Ok(board);
        }
        for enabled in &mut board.ground_plane {
            *enabled = self.read_flag()?;
        }
        if self.version >= 5 {
            let grid_and_viewport = 8 + 8 + 4 + 4;
            let active_layer = 4;
            let layer_visibility = 7 + 1 + 1;
            self.skip(grid_and_viewport + active_layer + layer_visibility)?;
            self.read_fixed_string(200)?;
            self.read_fixed_string(200)?;
            let scanned_copy = 4 * 6;
            let unknown = 4 * 2;
            let center = 4 + 4;
            self.skip(scanned_copy + unknown + center)?;
            board.is_multilayer = self.read_flag()?;
        } else {
            self.skip(19 + 4 + 7 + 400 + 33)?;
            if self.version == 4 {
                let center = 4 + 4;
                self.skip(center)?;
            }
        }
        Ok(board)
    }

    fn parse_objects(&mut self, too_many: &str) -> R<Vec<Object>> {
        let count = self.read_count(MAX_OBJECTS, too_many)?;
        (0..count).map(|_| self.parse_object(false)).collect()
    }

    fn parse_groups(&mut self) -> R<Vec<u32>> {
        let count = self.read_count(MAX_GROUPS, "Too many groups in Sprint Layout object")?;
        (0..count).map(|_| self.read_unsigned()).collect()
    }

    fn parse_points(&mut self) -> R<Vec<Point>> {
        let count = self.read_count(MAX_POINTS, "Too many points in Sprint Layout object")?;
        let mut points = Vec::new();
        for _ in 0..count {
            let point = Point { x: self.read_coord()?, y: self.read_coord()? };
            if point.x == 0.0 || point.x.is_normal() {
                points.push(point);
            } else {
                self.pos -= 8;
            }
        }
        Ok(points)
    }

    fn parse_object(&mut self, is_text_child: bool) -> R<Object> {
        let kind = object_type(self.read_u8()?)?;
        let mut object = Object {
            kind,
            x: self.read_coord()?,
            y: self.read_coord()?,
            outer: self.read_coord()?,
            inner: self.read_coord()?,
            line_width: self.read_signed()?,
            layer: 0,
            tht_shape: 0,
            component_id: 0,
            start_angle: 0,
            filled: false,
            clearance: 0,
            mirror_v: false,
            mirror_h: false,
            keepout: false,
            rotation: 0,
            plated: false,
            soldermask: false,
            text: Vec::new(),
            identifier: Vec::new(),
            groups: Vec::new(),
            points: Vec::new(),
            text_children: Vec::new(),
            component: None,
        };
        self.skip(1)?;
        object.layer = self.read_u8()?;
        object.tht_shape = self.read_u8()?;
        match self.version {
            5.. => self.parse_attributes_v5(&mut object, is_text_child)?,
            4 => self.parse_attributes_v4(&mut object, is_text_child)?,
            _ => self.parse_attributes_v3(&mut object)?,
        }
        if self.version >= 2 && !is_text_child {
            object.groups = self.parse_groups()?;
        }
        match kind {
            ObjectType::OutlineText | ObjectType::Segment | ObjectType::Circle => {}
            ObjectType::Poly | ObjectType::Line => object.points = self.parse_points()?,
            ObjectType::ThtPad | ObjectType::SmdPad if self.version >= 5 => object.points = self.parse_points()?,
            ObjectType::ThtPad if self.version >= 3 => self.skip(4)?,
            ObjectType::ThtPad | ObjectType::SmdPad => {}
            ObjectType::StrokeText => self.parse_stroke_text(&mut object)?,
        }
        Ok(object)
    }

    fn parse_attributes_v5(&mut self, object: &mut Object, is_text_child: bool) -> R<()> {
        self.skip(4)?;
        object.component_id = self.read_u16()?;
        self.skip(1)?;
        object.start_angle = self.read_i32()?;
        self.skip(5)?;
        object.filled = self.read_flag()?;
        object.clearance = self.read_i32()?;
        self.skip(5)?;
        object.mirror_h = self.read_flag()?;
        object.mirror_v = self.read_flag()?;
        object.keepout = self.read_flag()?;
        object.rotation = self.read_i32()?;
        object.plated = self.read_flag()?;
        object.soldermask = self.read_flag()?;
        self.skip(18)?;
        if !is_text_child {
            object.text = self.read_var_string()?;
            object.identifier = self.read_var_string()?;
        }
        Ok(())
    }

    fn parse_attributes_v4(&mut self, object: &mut Object, is_text_child: bool) -> R<()> {
        self.skip(4 + 3)?;
        object.start_angle = self.read_i32()?;
        self.skip(5)?;
        object.filled = self.read_flag()?;
        object.clearance = self.read_i32()?;
        self.skip(9)?;
        object.mirror_h = self.read_flag()?;
        object.mirror_v = self.read_flag()?;
        object.keepout = self.read_flag()?;
        self.skip(18)?;
        if !is_text_child {
            object.text = self.read_var_string()?;
        }
        Ok(())
    }

    fn parse_attributes_v3(&mut self, object: &mut Object) -> R<()> {
        if object.kind == ObjectType::OutlineText {
            object.text = self.read_fixed_string(15)?;
            self.skip(7)?;
            object.rotation = i32::from(self.read_i16()?);
            return self.skip(if self.version >= 3 { 25 } else { 10 });
        }
        if self.version < 3 {
            return self.skip(35);
        }
        self.skip(23)?;
        object.start_angle = self.read_i32()?;
        self.skip(3)?;
        object.mirror_h = self.read_flag()?;
        object.mirror_v = self.read_flag()?;
        self.skip(1)?;
        object.clearance = self.read_i32()?;
        self.skip(13)
    }

    fn parse_stroke_text(&mut self, object: &mut Object) -> R<()> {
        let count = self.read_u32()?;
        if count > MAX_CHILDREN {
            return Err("Too many text children in Sprint Layout object".into());
        }
        object.text_children = (0..count).map(|_| self.parse_object(true)).collect::<R<_>>()?;
        if self.version >= 6 && object.tht_shape == 1 {
            let offset_and_center_mode = 4 + 4 + 1;
            self.skip(offset_and_center_mode)?;
            object.component = Some(ComponentData {
                rotation: self.array().map(f64::from_le_bytes)?,
                package: self.read_var_string()?,
                comment: self.read_var_string()?,
            });
            self.skip(1)?;
        }
        Ok(())
    }

    fn skip_connections(&mut self, board: &BoardData) -> R<()> {
        for _ in board.objects.iter().filter(|object| matches!(object.kind, ObjectType::ThtPad | ObjectType::SmdPad)) {
            for _ in 0..self.read_unsigned()? {
                self.read_unsigned()?;
            }
        }
        Ok(())
    }

    fn parse_trailer(&mut self) -> R<()> {
        if self.version >= 4 {
            self.skip(4)?;
            for _ in 0..3 {
                self.read_fixed_string(100)?;
            }
            self.read_var_string()?;
        }
        Ok(())
    }
}

pub fn has_board_header(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[0] <= NEWEST_VERSION && bytes[1..4] == MAGIC
}

fn parse_file_start(bytes: &[u8]) -> R<Reader<'_>> {
    if bytes.len() < 8 {
        return Err("File is too small to be a Sprint Layout file".into());
    }
    if !has_board_header(bytes) {
        return Err("Invalid Sprint Layout file header".into());
    }
    Ok(Reader { bytes, pos: 4, version: bytes[0] })
}

pub fn parse_board_file(bytes: &[u8]) -> R<FileData> {
    let mut reader = parse_file_start(bytes)?;
    let count = if reader.version >= 3 { reader.read_unsigned()? } else { 1 };
    if count == 0 || count > MAX_BOARDS {
        return Err("Invalid board count in Sprint Layout file".into());
    }
    let mut boards = Vec::new();
    for _ in 0..count {
        let mut board = reader.parse_board_header()?;
        board.objects = reader.parse_objects("Too many objects in Sprint Layout board")?;
        if reader.version >= 3 {
            reader.skip_connections(&board)?;
        }
        boards.push(board);
    }
    reader.parse_trailer()?;
    Ok(FileData { version: reader.version, boards })
}

pub fn parse_macro_file(bytes: &[u8]) -> R<FileData> {
    let mut reader = parse_file_start(bytes)?;
    let objects = reader.parse_objects("Too many objects in Sprint Layout file")?;
    Ok(FileData { version: reader.version, boards: vec![BoardData { objects, ..BoardData::default() }] })
}
