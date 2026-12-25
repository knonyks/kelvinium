// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/autotrax/autotrax_parser.cpp and autotrax_model.h.

use crate::import::common::wx_log::WxLog;
use crate::import::pcad::common::{to_c_double, to_long, trim};

pub const LAYER_TOP_COPPER: i32 = 1;
pub const LAYER_MID1: i32 = 2;
pub const LAYER_MID2: i32 = 3;
pub const LAYER_MID3: i32 = 4;
pub const LAYER_MID4: i32 = 5;
pub const LAYER_BOTTOM_COPPER: i32 = 6;
pub const LAYER_TOP_SILK: i32 = 7;
pub const LAYER_BOTTOM_SILK: i32 = 8;
pub const LAYER_GND_PLANE: i32 = 9;
pub const LAYER_POWER_PLANE: i32 = 10;
pub const LAYER_BOARD: i32 = 11;
pub const LAYER_KEEPOUT: i32 = 12;
pub const LAYER_MULTI: i32 = 13;

pub struct Track {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub width: f64,
    pub layer: i32,
}

pub struct Arc {
    pub center_x: f64,
    pub center_y: f64,
    pub radius: f64,
    pub segments: i32,
    pub width: f64,
    pub layer: i32,
}

pub struct Via {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
    pub drill: f64,
}

pub struct Pad {
    pub x: f64,
    pub y: f64,
    pub x_size: f64,
    pub y_size: f64,
    pub shape: i32,
    pub drill: f64,
    pub plane_flags: i32,
    pub layer: i32,
    pub name: String,
}

pub struct Fill {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub layer: i32,
}

pub struct Text {
    pub x: f64,
    pub y: f64,
    pub height: f64,
    pub direction: i32,
    pub mirrored: bool,
    pub width: f64,
    pub layer: i32,
    pub text: String,
}

#[derive(Default)]
pub struct Primitives {
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub vias: Vec<Via>,
    pub pads: Vec<Pad>,
    pub fills: Vec<Fill>,
    pub texts: Vec<Text>,
}

pub struct Component {
    pub refdes: String,
    pub name: String,
    pub value: String,
    pub x: f64,
    pub y: f64,
    pub refdes_text: Option<Text>,
    pub value_text: Option<Text>,
    pub refdes_visible: bool,
    pub value_visible: bool,
    pub items: Primitives,
}

pub struct NetNode {
    pub net_name: String,
    pub node: String,
}

#[derive(Default)]
pub struct BoardData {
    pub items: Primitives,
    pub components: Vec<Component>,
    pub net_nodes: Vec<NetNode>,
}

fn to_double(token: &str) -> f64 {
    let mut value = 0.0;
    to_c_double(token, &mut value);
    value
}

fn to_int(token: &str) -> i32 {
    let mut value = 0;
    to_long(token, &mut value);
    value as i32
}

fn is_header(line: &str) -> bool {
    line.starts_with("PCB FILE 4") || line.starts_with("PCB FILE 5")
}

pub fn sniff(contents: &str) -> bool {
    contents.split('\n').map(trim).find(|line| !line.is_empty() && !line.starts_with('#')).is_some_and(|line| is_header(&line))
}

fn tokenize(line: &str) -> Vec<&str> {
    line.split([' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()).collect()
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    index: usize,
    log: &'a mut WxLog,
}

impl Parser<'_> {
    fn next_line(&mut self) -> Option<String> {
        let line = trim(self.lines.get(self.index)?);
        self.index += 1;
        Some(line)
    }

    fn warn(&mut self, message: &str) {
        self.log.warning(&format!("Autotrax import, line {}: {message}", self.index));
    }

    fn parse_track(&mut self) -> Option<Track> {
        let line = self.next_line()?;
        let tok = tokenize(&line);
        if tok.len() < 6 {
            self.warn("insufficient track fields");
            return None;
        }
        Some(Track {
            x1: to_double(tok[0]),
            y1: to_double(tok[1]),
            x2: to_double(tok[2]),
            y2: to_double(tok[3]),
            width: to_double(tok[4]),
            layer: to_int(tok[5]),
        })
    }

    fn parse_arc(&mut self) -> Option<Arc> {
        let line = self.next_line()?;
        let tok = tokenize(&line);
        if tok.len() < 6 {
            self.warn("insufficient arc fields");
            return None;
        }
        Some(Arc {
            center_x: to_double(tok[0]),
            center_y: to_double(tok[1]),
            radius: to_double(tok[2]),
            segments: to_int(tok[3]),
            width: to_double(tok[4]),
            layer: to_int(tok[5]),
        })
    }

    fn parse_via(&mut self) -> Option<Via> {
        let line = self.next_line()?;
        let tok = tokenize(&line);
        if tok.len() < 4 {
            self.warn("insufficient via fields");
            return None;
        }
        Some(Via { x: to_double(tok[0]), y: to_double(tok[1]), diameter: to_double(tok[2]), drill: to_double(tok[3]) })
    }

    fn parse_pad(&mut self) -> Option<Pad> {
        let line = self.next_line()?;
        let tok = tokenize(&line);
        if tok.len() < 8 {
            self.warn("insufficient pad fields");
            self.next_line();
            return None;
        }
        Some(Pad {
            x: to_double(tok[0]),
            y: to_double(tok[1]),
            x_size: to_double(tok[2]),
            y_size: to_double(tok[3]),
            shape: to_int(tok[4]),
            drill: to_double(tok[5]),
            plane_flags: to_int(tok[6]),
            layer: to_int(tok[7]),
            name: self.next_line().unwrap_or_default(),
        })
    }

    fn parse_fill(&mut self) -> Option<Fill> {
        let line = self.next_line()?;
        let tok = tokenize(&line);
        if tok.len() < 5 {
            self.warn("insufficient fill fields");
            return None;
        }
        Some(Fill { x1: to_double(tok[0]), y1: to_double(tok[1]), x2: to_double(tok[2]), y2: to_double(tok[3]), layer: to_int(tok[4]) })
    }

    fn parse_text(&mut self) -> Option<Text> {
        let line = self.next_line()?;
        let mut text = self.parse_text_data(&line)?;
        text.text = self.next_line().unwrap_or_default();
        Some(text)
    }

    fn parse_text_data(&mut self, line: &str) -> Option<Text> {
        let tok = tokenize(line);
        if tok.len() < 6 {
            self.warn("insufficient text fields");
            return None;
        }
        let rotation = to_int(tok[3]);
        Some(Text {
            x: to_double(tok[0]),
            y: to_double(tok[1]),
            height: to_double(tok[2]),
            direction: rotation & 3,
            mirrored: rotation & 16 != 0,
            width: to_double(tok[4]),
            layer: to_int(tok[5]),
            text: String::new(),
        })
    }

    fn parse_primitive(&mut self, kind: &str, out: &mut Primitives) {
        match kind {
            "T" => out.tracks.extend(self.parse_track()),
            "A" => out.arcs.extend(self.parse_arc()),
            "V" => out.vias.extend(self.parse_via()),
            "F" => out.fills.extend(self.parse_fill()),
            "P" => out.pads.extend(self.parse_pad()),
            "S" => out.texts.extend(self.parse_text()),
            _ => {}
        }
    }

    fn parse_label(&mut self) -> Option<Text> {
        let line = self.next_line()?;
        self.parse_text_data(&line)
    }

    fn parse_component(&mut self) -> Component {
        let mut out = Component {
            refdes: self.next_line().unwrap_or_default(),
            name: self.next_line().unwrap_or_default(),
            value: self.next_line().unwrap_or_default(),
            x: 0.0,
            y: 0.0,
            value_text: self.parse_label(),
            refdes_text: self.parse_label(),
            refdes_visible: true,
            value_visible: true,
            items: Primitives::default(),
        };
        if let Some(line) = self.next_line() {
            let tok = tokenize(&line);
            if tok.len() >= 2 {
                out.x = to_double(tok[0]);
                out.y = to_double(tok[1]);
                if tok.len() >= 4 {
                    out.refdes_visible = to_int(tok[2]) != 2;
                    out.value_visible = to_int(tok[3]) != 2;
                }
            } else {
                self.warn("insufficient component fields");
            }
        }
        while let Some(keyword) = self.next_line() {
            if keyword.starts_with("ENDCOMP") {
                break;
            }
            if let Some(kind) = keyword.strip_prefix('C') {
                self.parse_primitive(kind, &mut out.items);
            }
        }
        out
    }

    fn parse_net_def(&mut self, net_nodes: &mut Vec<NetNode>) {
        let Some(net_name) = self.next_line() else { return };
        let mut in_net = false;
        let mut in_node_table = false;
        while let Some(line) = self.next_line() {
            if line.starts_with("ENDPCB") {
                self.index -= 1;
                return;
            }
            match line.chars().next() {
                None => {}
                Some('[') => while self.next_line().is_some_and(|line| line != "]") {},
                Some('(') => in_net = true,
                Some(')') => return,
                Some('{') => in_node_table = true,
                Some('}') => in_node_table = false,
                Some(_) => {
                    if in_net && !in_node_table && !net_name.is_empty() {
                        net_nodes.push(NetNode { net_name: net_name.clone(), node: line });
                    }
                }
            }
        }
    }
}

pub fn parse(contents: &str, log: &mut WxLog) -> Option<BoardData> {
    let mut parser = Parser { lines: contents.split('\n').collect(), index: 0, log };
    if contents.ends_with('\n') || contents.is_empty() {
        parser.lines.pop();
    }
    let mut board = BoardData::default();
    let mut have_header = false;
    while let Some(keyword) = parser.next_line() {
        if is_header(&keyword) {
            have_header = true;
        } else if keyword.starts_with("ENDPCB") {
            break;
        } else if keyword.starts_with("NETDEF") {
            parser.parse_net_def(&mut board.net_nodes);
        } else if keyword.starts_with("COMP") {
            board.components.push(parser.parse_component());
        } else if let Some(kind) = keyword.strip_prefix('F') {
            parser.parse_primitive(kind, &mut board.items);
        }
    }
    have_header.then_some(board)
}
