// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr footprint model parsing and formatting, with the extruded body of KiCad 11.0.0-rc1.

use crate::kiid::Kiid;
use crate::pcb::layer::PcbLayerId;

use super::{Out, Parser, Result, Tok, format_double2str, iu, quote};

#[derive(Debug, Clone, PartialEq)]
pub struct Model3d {
    pub filename: String,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub rotation: [f64; 3],
    pub opacity: f64,
    pub show: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyOutline {
    Auto,
    Pads,
    Layer(PcbLayerId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyMaterial {
    Plastic,
    Matte,
    Metal,
    Copper,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtrudedBody {
    pub uuid: Kiid,
    pub show: bool,
    pub height: i32,
    pub standoff: i32,
    pub outline: BodyOutline,
    pub material: BodyMaterial,
    pub color: Option<[f64; 4]>,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub rotation: [f64; 3],
}

fn xyz(p: &mut Parser) -> Result<[f64; 3]> {
    p.need_left()?;
    p.next()?;
    if !p.is("xyz") {
        return Err(p.lx.expecting("xyz"));
    }
    let v = [p.parse_double("x value")?, p.parse_double("y value")?, p.parse_double("z value")?];
    p.need_right()?;
    p.need_right()?;
    Ok(v)
}

impl Parser<'_> {
    pub(super) fn parse_model_or_body(&mut self, fp: &mut super::Footprint) -> Result<()> {
        let token = self.next()?;
        if token != Tok::Left {
            if !super::super::lexer::Lexer::is_symbol(token) && token != Tok::Number {
                return Err(self.lx.expecting("a symbol or number"));
            }
            let model = self.parse_3d_model()?;
            fp.models.push(model);
            return Ok(());
        }
        self.next()?;
        if !self.is("type") {
            return Err(self.lx.expecting("type"));
        }
        self.lx.need_symbol()?;
        if !self.is("extruded") {
            return Err(self.lx.expecting("extruded"));
        }
        self.need_right()?;
        let body = fp.body.get_or_insert_with(|| {
            Box::new(ExtrudedBody {
                uuid: Kiid::random(),
                show: true,
                height: 0,
                standoff: 0,
                outline: BodyOutline::Auto,
                material: BodyMaterial::Plastic,
                color: None,
                offset: [0.0; 3],
                scale: [1.0; 3],
                rotation: [0.0; 3],
            })
        });
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            match self.keyword().as_str() {
                "hide" => body.show = !self.parse_maybe_absent_bool(true)?,
                "uuid" => body.uuid = self.parse_uuid()?,
                "overall_height" => body.height = self.closing(|p| p.parse_board_units("overall height"))?,
                "body_pcb_gap" => body.standoff = self.closing(|p| p.parse_board_units("body pcb gap"))?,
                "layer" => match self.closing(Self::parse_text)?.as_str() {
                    "auto" => body.outline = BodyOutline::Auto,
                    "pad_bbox" => body.outline = BodyOutline::Pads,
                    name => {
                        if let Some(layer) = PcbLayerId::name_to_layer(name) {
                            body.outline = BodyOutline::Layer(layer);
                        }
                    }
                },
                "material" => {
                    body.material = match self.closing(Self::parse_text)?.as_str() {
                        "matte" => BodyMaterial::Matte,
                        "metal" => BodyMaterial::Metal,
                        "copper" => BodyMaterial::Copper,
                        _ => BodyMaterial::Plastic,
                    };
                }
                "color" => {
                    self.lx.need_symbol_or_number()?;
                    body.color = if self.is("unspecified") {
                        None
                    } else {
                        Some([self.lx.parse_double_cur()?, self.parse_double("green")?, self.parse_double("blue")?, self.parse_double("alpha")?])
                    };
                    self.need_right()?;
                }
                "offset" => body.offset = xyz(self)?,
                "scale" => body.scale = xyz(self)?,
                "rotate" => body.rotation = xyz(self)?,
                _ => return Err(self.lx.expecting("hide, uuid, overall_height, body_pcb_gap, layer, material, color, offset, scale, or rotate")),
            }
        }
        Ok(())
    }

    fn parse_3d_model(&mut self) -> Result<Model3d> {
        let mut model = Model3d {
            filename: self.text(),
            offset: [0.0; 3],
            scale: [1.0; 3],
            rotation: [0.0; 3],
            opacity: 1.0,
            show: true,
        };
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let token = self.keyword();
            match token.as_str() {
                "at" => {
                    let v = xyz(self)?;
                    let inch = f64::from(25.4f32);
                    model.offset = [v[0] * inch, v[1] * inch, v[2] * inch];
                }
                "hide" => model.show = !self.parse_maybe_absent_bool(true)?,
                "opacity" => model.opacity = self.closing(|p| p.parse_double("opacity value"))?,
                "offset" => model.offset = xyz(self)?,
                "scale" => model.scale = xyz(self)?,
                "rotate" => model.rotation = xyz(self)?,
                _ => return Err(self.lx.expecting("at, hide, opacity, offset, scale, or rotate")),
            }
        }
        Ok(model)
    }
}

fn triple(v: &[f64; 3]) -> String {
    format!("{} {} {}", format_double2str(v[0]), format_double2str(v[1]), format_double2str(v[2]))
}

impl Out<'_> {
    pub(super) fn format_extruded_body(&mut self, body: &ExtrudedBody) {
        if body.height <= 0 {
            return;
        }
        self.print("(model(type extruded)");
        self.format_uuid(&body.uuid);
        self.format_bool("hide", !body.show);
        let layer = match body.outline {
            BodyOutline::Auto => "auto".to_owned(),
            BodyOutline::Pads => "pad_bbox".to_owned(),
            BodyOutline::Layer(layer) => quote(&layer.name()),
        };
        let material = match body.material {
            BodyMaterial::Plastic => "plastic",
            BodyMaterial::Matte => "matte",
            BodyMaterial::Metal => "metal",
            BodyMaterial::Copper => "copper",
        };
        let color = body.color.map_or_else(|| "unspecified".to_owned(), |color| color.map(format_double2str).join(" "));
        self.print(&format!("(overall_height {})(body_pcb_gap {})(layer {layer})(material {material})(color {color})", iu(body.height), iu(body.standoff)));
        self.print(&format!("(offset (xyz {}))(scale (xyz {}))(rotate (xyz {})))", triple(&body.offset), triple(&body.scale), triple(&body.rotation)));
    }

    pub(super) fn format_3d_model(&mut self, model: &Model3d) {
        if model.filename.is_empty() {
            return;
        }
        self.print(&format!("(model {}", quote(&model.filename)));
        if !model.show {
            self.format_bool("hide", true);
        }
        if model.opacity != 1.0 {
            self.print(&format!("(opacity {:.4})", model.opacity));
        }
        self.print(&format!("(offset (xyz {}))", triple(&model.offset)));
        self.print(&format!("(scale (xyz {}))", triple(&model.scale)));
        self.print(&format!("(rotate (xyz {}))", triple(&model.rotation)));
        self.print(")");
    }
}
