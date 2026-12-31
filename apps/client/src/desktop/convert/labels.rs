//! Labels for the currently applicable conversion controls.

use urg_converter::{
    BreakLayout, DragMapping, FireworkLayout, FlickMapping, LaneSource, MineLayout, SlideFlickLayout, StarLayout,
    Strategy, Target, TouchLayout,
};
use urg_wasm::Format;

use crate::convert::{Choice, Destination, Form, Loaded};
use crate::model::Model;

pub fn format(value: Format) -> &'static str {
    match value {
        Format::Adx => "ADX",
        Format::Pez => "PEZ",
        Format::Urc => "URC",
        Format::Simai => "Simai / MajSimai",
        Format::Rpe => "RPE",
        Format::Ma2 => "MA2",
        Format::Pec => "PEC",
        Format::Pbc => "PBC",
        Format::Pgr => "Phigros JSON",
    }
}

pub fn toggle(model: &Model, enabled: bool) -> &'static str {
    if enabled {
        model.t("是", "Yes")
    } else {
        model.t("否", "No")
    }
}

pub fn field(model: &Model, value: Target) -> &'static str {
    match value {
        Target::Lines => model.t("下落式", "Falling"),
        Target::Ring => model.t("圆环式", "Ring"),
    }
}

pub fn describe(model: &Model, loaded: &Loaded, choice: Choice) -> (&'static str, String) {
    describe_form(model, loaded, &loaded.form, choice)
}

/// The name of `choice` and its value in `f`, a form for `loaded`, such as one of the choices a list offers.
pub fn describe_form(model: &Model, loaded: &Loaded, f: &Form, choice: Choice) -> (&'static str, String) {
    let o = f.rules;
    let t = |zh, en| model.t(zh, en);
    let (name, value) = match choice {
        Choice::Destination => (
            t("输出格式", "Format"),
            match f.dest {
                Destination::Archive => t("URC 谱包", "URC archive"),
                Destination::File(Format::Urc) => "urc.json",
                Destination::File(writer) => format(writer),
            },
        ),
        Choice::Difficulty => {
            let label = t("难度", "Difficulty");
            if f.dest.multiple() && f.all {
                (label, t("全部难度", "All difficulties"))
            } else if let Some(chart) = loaded.source.inspection.info.charts.get(f.index) {
                let text = format!("{} {}", chart.name, chart.level);
                return (
                    label,
                    if text.trim().is_empty() {
                        chart.id.clone()
                    } else {
                        text.trim().to_owned()
                    },
                );
            } else {
                (label, "—")
            }
        }
        Choice::Field => (
            t("附加玩法", "Add layout"),
            f.field.map_or(t("保留现有玩法", "Keep existing"), |v| field(model, v)),
        ),
        Choice::Encoding => (t("包内格式", "Encoding"), format(f.encoding)),
        Choice::Policy => (
            t("转换策略", "Strategy"),
            match o.strategy {
                Strategy::Strict => t("严格", "Strict"),
                Strategy::Gameplay => t("玩法优先", "Gameplay"),
                Strategy::Presentation => t("演出优先", "Presentation"),
                Strategy::BestEffort => t("尽力还原", "Best effort"),
            },
        ),
        Choice::Original => (t("附带原谱", "Keep original"), toggle(model, f.keep)),
        Choice::Advanced => (
            t("详细选项", "Advanced"),
            if f.advanced {
                t("收起", "Collapse")
            } else {
                t("展开", "Expand")
            },
        ),
        Choice::Lanes => (
            t("轨道来源", "Lane source"),
            match o.lanes {
                LaneSource::Screen => t("画面位置", "Screen"),
                LaneSource::Line => t("线内位置", "Line"),
            },
        ),
        Choice::Drags => (
            "Drag",
            match o.drags {
                DragMapping::Slide => "Slide",
                DragMapping::Tap => "Tap",
            },
        ),
        Choice::Flicks => (
            "Flick",
            match o.flicks {
                FlickMapping::BreakEx => "Break EX",
                FlickMapping::Break => "Break",
                FlickMapping::Ex => "EX",
                FlickMapping::Tap => "Tap",
            },
        ),
        Choice::Touches => (
            "Touch",
            match o.touches {
                TouchLayout::Hover => t("悬停", "Hover"),
                TouchLayout::Converge => t("收拢", "Converge"),
                TouchLayout::Line => t("判定线", "On line"),
            },
        ),
        Choice::Stars => (
            t("星星头", "Stars"),
            match o.stars {
                StarLayout::Plain => t("普通", "Plain"),
                StarLayout::Spin => t("旋转", "Spin"),
            },
        ),
        Choice::Fireworks => (
            t("烟花", "Fireworks"),
            match o.fireworks {
                FireworkLayout::None => t("关闭", "None"),
                FireworkLayout::Lines => t("判定线", "Lines"),
            },
        ),
        Choice::Breaks => (
            "Break",
            match o.breaks {
                BreakLayout::Marker => t("标记", "Marker"),
                BreakLayout::Flick => "Flick",
            },
        ),
        Choice::Slides => (
            t("滑条 Flick", "Slide flicks"),
            match o.slide_flicks {
                SlideFlickLayout::None => t("关闭", "None"),
                SlideFlickLayout::Head => t("起点", "Head"),
                SlideFlickLayout::End => t("终点", "End"),
            },
        ),
        Choice::Mines => (
            t("地雷", "Mines"),
            match o.mines {
                MineLayout::Block => t("噪域", "Noise areas"),
                MineLayout::Drop | MineLayout::Fake => t("省略", "Drop"),
            },
        ),
        Choice::Reader | Choice::Restore | Choice::Level | Choice::Width => ("", ""),
    };
    (name, value.to_owned())
}
