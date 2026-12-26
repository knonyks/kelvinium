// Port of KiCad 10.0.8 pcbnew/pcb_generator.cpp, pcbnew/generators/pcb_tuning_pattern.h: the getters and setters of PCB_GENERATOR and PCB_TUNING_PATTERN.

use crate::pcb::generator::{
    DEFAULT_DELAY_TOLERANCE, DEFAULT_LENGTH_TOLERANCE, DELAY_UNCONSTRAINED, Generator, LENGTH_UNCONSTRAINED, MeanderSide, MinOptMax,
    TuningMode, TuningPattern, skew_target, target,
};
use crate::geom::V2;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::via_stack::ViaStack;
use crate::pcb::via_stitch::{StitchLayout, ViaStitch};

use super::access::*;
use super::core::Accessor;
use super::effects::Effect;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

fn generator_of<'a>(item: &'a ItemRef) -> &'a Generator {
    match item {
        ItemRef::TuningPattern(g) => g,
        _ => wrong_item(),
    }
}

fn pattern_of<'a>(item: &'a ItemRef) -> &'a TuningPattern {
    &generator_of(item).pattern
}

fn pattern_mut<'a>(item: &'a mut ItemMut) -> &'a mut TuningPattern {
    match item {
        ItemMut::TuningPattern(g) => &mut g.pattern,
        _ => wrong_item(),
    }
}

fn constrained(range: MinOptMax<i64>, unconstrained: i64) -> Value {
    Value::OptInt((range.opt != unconstrained).then_some(range.opt as i32))
}

pub fn generator(name: &str) -> Option<Accessor> {
    match name {
        "Update Order" => read_write(|_, i| Ok(Value::Int(generator_of(i).update_order)), |_, i, v| {
            match i {
                ItemMut::TuningPattern(g) => g.update_order = int(v),
                _ => wrong_item(),
            }
            Ok(())
        }),
        _ => None,
    }
}

fn stitch_of<'a>(item: &'a ItemRef) -> &'a ViaStitch {
    super::tables::pcb_via_stitch::stitch_of(item).unwrap_or_else(|| wrong_item())
}

fn stitch_mut<'a>(item: &'a mut ItemMut) -> &'a mut ViaStitch {
    match item {
        ItemMut::TuningPattern(area) => area.stitch.as_deref_mut().unwrap_or_else(|| wrong_item()),
        _ => wrong_item(),
    }
}

fn set_stitch(item: &mut ItemMut, change: impl FnOnce(&mut ViaStitch)) -> Result<(), super::value::PropError> {
    change(stitch_mut(item));
    Ok(())
}

fn net_code(nets: &[String], name: &str) -> Value {
    Value::Enum(nets.iter().position(|net| net == name).unwrap_or(0) as i32)
}

fn net_name(nets: &[String], code: i32) -> String {
    usize::try_from(code).ok().and_then(|code| nets.get(code)).cloned().unwrap_or_default()
}

pub fn via_stack(name: &str) -> Option<Accessor> {
    fn stack_of<'a>(item: &'a ItemRef) -> &'a ViaStack {
        generator_of(item).stack.as_deref().unwrap_or_else(|| wrong_item())
    }
    match name {
        "Start Layer" => read_only(|_, i| Ok(Value::Enum(generator_of(i).layer.0))),
        "End Layer" => read_only(|_, i| Ok(Value::Enum(stack_of(i).end.0))),
        "Style" => read_only(|_, i| Ok(Value::Enum(i32::from(stack_of(i).staggered)))),
        "Use Netclass Values" => read_only(|_, i| Ok(Value::Bool(stack_of(i).use_netclass))),
        "Via Diameter" => read_only(|_, i| Ok(Value::Int(stack_of(i).size))),
        "Via Hole" => read_only(|_, i| Ok(Value::Int(stack_of(i).drill))),
        "Pitch" => read_only(|_, i| Ok(Value::Int(stack_of(i).pitch))),
        "Copper-filled" => read_only(|_, i| Ok(Value::Bool(stack_of(i).filled))),
        "Capped" => read_only(|_, i| Ok(Value::Bool(stack_of(i).capped))),
        _ => None,
    }
}

pub fn via_stitch(name: &str) -> Option<Accessor> {
    match name {
        "Size" => read_write(|_, i| Ok(Value::Int(stitch_of(i).via.width(F_CU))), |_, i, v| {
            let size = int(v);
            set_stitch(i, |stitch| stitch.via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(size, size))
        }),
        "Drill" => read_write(|_, i| Ok(Value::Int(stitch_of(i).via.padstack.drill.size.x)), |_, i, v| {
            let size = int(v);
            set_stitch(i, |stitch| stitch.via.padstack.drill.size = V2::new(size, size))
        }),
        "Pitch" => read_write(|_, i| Ok(Value::Int(stitch_of(i).pitch)), |_, i, v| set_stitch(i, |stitch| stitch.pitch = int(v))),
        "Layout" => read_write(|_, i| Ok(Value::Enum(stitch_of(i).layout as i32)), |_, i, v| {
            set_stitch(i, |stitch| stitch.set_layout(StitchLayout::ALL.get(int(v) as usize).copied().unwrap_or_default()))
        }),
        "Mode" => read_write(|_, i| Ok(Value::Enum(i32::from(stitch_of(i).guards))), |_, i, v| set_stitch(i, |stitch| stitch.set_guards(int(v) == 1))),
        "Seed" => read_write(|_, i| Ok(Value::Int(stitch_of(i).seed as i32)), |_, i, v| set_stitch(i, |stitch| stitch.seed = int(v) as u32)),
        "Net" => read_write(|cx, i| Ok(net_code(cx.nets, &stitch_of(i).net_name)), |cx, i, v| set_stitch(i, |stitch| stitch.net_name = net_name(cx.nets, int(v)))),
        "Guarded Net" => read_write(|cx, i| Ok(net_code(cx.nets, &stitch_of(i).guarded_net_name)), |cx, i, v| {
            set_stitch(i, |stitch| stitch.guarded_net_name = net_name(cx.nets, int(v)))
        }),
        _ => None,
    }
}

pub fn tuning_pattern(name: &str) -> Option<Accessor> {
    match name {
        "Layer" => read_write(
            |cx, i| Ok(Value::Enum(cx.generator.track.map_or(generator_of(i).layer, |t| t.layer).0)),
            |cx, i, v| {
                let layer = PcbLayerId(int(v));
                match i {
                    ItemMut::TuningPattern(g) => g.layer = layer,
                    _ => wrong_item(),
                }
                cx.emit(Effect::MemberLayer(layer))
            },
        ),
        "Width" => read_write(
            |cx, i| Ok(Value::Int(cx.generator.track.map_or(pattern_of(i).track_width, |t| t.width))),
            |_, i, v| {
                pattern_mut(i).track_width = int(v);
                Ok(())
            },
        ),
        "Net" => read_write(
            |cx, _| Ok(Value::Enum(cx.generator.net)),
            |cx, i, v| {
                let code = int(v);
                pattern_mut(i).last_net_name = usize::try_from(code).ok().and_then(|c| cx.nets.get(c)).cloned().unwrap_or_default();
                cx.emit(Effect::MemberNet(code))
            },
        ),
        "Soldermask" => read_write(
            |cx, _| Ok(Value::Bool(cx.generator.track.is_none_or(|t| t.has_solder_mask))),
            |cx, _, v| cx.emit(Effect::MemberSolderMask(boolean(v))),
        ),
        "Soldermask Margin Override" => read_write(
            |cx, _| Ok(Value::OptInt(cx.generator.track.and_then(|t| t.solder_mask_margin))),
            |cx, _, v| cx.emit(Effect::MemberSolderMaskMargin(opt_int(v))),
        ),
        "End X" => read_write(|_, i| Ok(Value::Int(pattern_of(i).end.x)), |_, i, v| {
            pattern_mut(i).end.x = int(v);
            Ok(())
        }),
        "End Y" => read_write(|_, i| Ok(Value::Int(pattern_of(i).end.y)), |_, i, v| {
            pattern_mut(i).end.y = int(v);
            Ok(())
        }),
        "Tuning Mode" => read_only(|_, i| {
            Ok(Value::Enum(match pattern_of(i).tuning_mode {
                TuningMode::Single => 0,
                TuningMode::DiffPair => 1,
                TuningMode::DiffPairSkew => 2,
            }))
        }),
        "Min Amplitude" => read_write(|_, i| Ok(Value::Int(pattern_of(i).min_amplitude)), |_, i, v| {
            let pattern = pattern_mut(i);
            pattern.min_amplitude = int(v).max(0);
            if pattern.max_amplitude < pattern.min_amplitude {
                pattern.max_amplitude = pattern.min_amplitude;
            }
            Ok(())
        }),
        "Max Amplitude" => read_write(|_, i| Ok(Value::Int(pattern_of(i).max_amplitude)), |_, i, v| {
            let pattern = pattern_mut(i);
            pattern.max_amplitude = int(v).max(0);
            if pattern.max_amplitude < pattern.min_amplitude {
                pattern.min_amplitude = pattern.max_amplitude;
            }
            Ok(())
        }),
        "Initial Side" => read_write(
            |_, i| {
                Ok(Value::Enum(match pattern_of(i).initial_side {
                    MeanderSide::Left => 0,
                    MeanderSide::Right => 1,
                    MeanderSide::Default => 2,
                }))
            },
            |_, i, v| {
                pattern_mut(i).initial_side = match int(v) {
                    0 => MeanderSide::Left,
                    1 => MeanderSide::Right,
                    _ => MeanderSide::Default,
                };
                Ok(())
            },
        ),
        "Min Spacing" => read_write(|_, i| Ok(Value::Int(pattern_of(i).spacing)), |_, i, v| {
            pattern_mut(i).spacing = int(v);
            Ok(())
        }),
        "Corner Radius %" => read_write(|_, i| Ok(Value::Int(pattern_of(i).corner_radius_percent)), |_, i, v| {
            pattern_mut(i).corner_radius_percent = int(v);
            Ok(())
        }),
        "Target Length" => read_write(
            |_, i| Ok(constrained(pattern_of(i).target_length, LENGTH_UNCONSTRAINED)),
            |_, i, v| {
                let pattern = pattern_mut(i);
                pattern.is_time_domain = false;
                let opt = opt_int(v).map_or(LENGTH_UNCONSTRAINED, i64::from);
                pattern.target_length = target(opt, LENGTH_UNCONSTRAINED, DEFAULT_LENGTH_TOLERANCE);
                Ok(())
            },
        ),
        "Target Delay" => read_write(
            |_, i| Ok(constrained(pattern_of(i).target_delay, DELAY_UNCONSTRAINED)),
            |_, i, v| {
                let pattern = pattern_mut(i);
                pattern.is_time_domain = true;
                let opt = opt_int(v).map_or(DELAY_UNCONSTRAINED, i64::from);
                pattern.target_delay = target(opt, DELAY_UNCONSTRAINED, DEFAULT_DELAY_TOLERANCE);
                Ok(())
            },
        ),
        "Target Skew" => read_write(|_, i| Ok(Value::Int(pattern_of(i).target_skew.opt)), |_, i, v| {
            pattern_mut(i).target_skew = skew_target(int(v));
            Ok(())
        }),
        "Target Skew Delay" => read_write(|_, i| Ok(Value::Int(pattern_of(i).target_skew_delay.opt)), |_, i, v| {
            pattern_mut(i).target_skew_delay = skew_target(int(v));
            Ok(())
        }),
        "Override Custom Rules" => read_write(|_, i| Ok(Value::Bool(pattern_of(i).override_custom_rules)), |_, i, v| {
            pattern_mut(i).override_custom_rules = boolean(v);
            Ok(())
        }),
        "Single-sided" => read_write(|_, i| Ok(Value::Bool(pattern_of(i).single_sided)), |_, i, v| {
            pattern_mut(i).single_sided = boolean(v);
            Ok(())
        }),
        "Rounded" => read_write(|_, i| Ok(Value::Bool(pattern_of(i).rounded)), |_, i, v| {
            pattern_mut(i).rounded = boolean(v);
            Ok(())
        }),
        _ => None,
    }
}
