//! Export, timing, and diagnostics for the exact file being offered for download.

use super::*;
use crate::convert::Product;

impl Pane {
    pub(super) fn result(model: &Model, width: f32) -> Self {
        let mut pane = Self::new(Icon::Pulse, model.t("成品与检查", "Output and checks"), width);
        let studio = &model.studio;
        if let Some(error) = &studio.error {
            pane.text(model.t("操作未完成", "Could not finish"), Tone::Alert);
            if let Some(urg_client::exchange::Error::UnreadableResource(path)) = error.downcast_ref() {
                pane.message(path, Tone::Muted);
                pane.message(
                    model.t(
                        "包内资源读取失败。请重新选择完整谱包，或同时选中谱包和同名替换文件。",
                        "Could not read this file. Choose an intact package or select it with a replacement file.",
                    ),
                    Tone::Normal,
                );
            } else {
                pane.message(&error.to_string(), Tone::Normal);
            }
        }
        match studio.done {
            Some(Done::Saved) => pane.text(model.t("已保存文件", "Saved file"), Tone::Good),
            Some(Done::Extracted(n)) => pane.text(
                format!(
                    "{} {}",
                    model.t("已解包", "Extracted"),
                    model.count(n, "个文件", "file", "files")
                ),
                Tone::Good,
            ),
            None => {}
        }
        let Some(out) = &studio.product else {
            if studio.error.is_none() {
                pane.message(
                    model.t(
                        "转换后将回读实际成品，核对音符数量和时间。",
                        "After conversion the player reopens the file to compare note counts and timing.",
                    ),
                    Tone::Muted,
                );
            }
            return pane;
        };
        pane.text(&out.file.name, Tone::Normal);
        let size = out.file.bytes.len();
        let summary = &out.report.summary;
        let detail = if summary.source_objects > 0 {
            format!(
                "{} → {}",
                summary.source_objects,
                model.count(summary.target_objects, "个对象", "object", "objects")
            )
        } else {
            model.count(out.comparisons().len(), "组时间对照", "timing check", "timing checks")
        };
        pane.text(format!("{:.1} KiB   ·   {detail}", size as f64 / 1024.0), Tone::Muted);
        pane.actions(
            vec![
                (model.t("打开成品", "Preview"), Command::Preview(Preview::File)),
                (model.t("保存文件", "Save file"), Command::Save(FileKind::Chart)),
            ],
            true,
        );
        let mut actions = vec![(model.t("JSON 报告", "JSON report"), Command::Save(FileKind::Json))];
        if out.target.is_some() {
            actions.push((model.t("HTML 报告", "HTML report"), Command::Save(FileKind::Html)));
        }
        if out.packed {
            actions.push((model.t("解包", "Unpack"), Command::Unpack(Side::Output)));
        }
        pane.actions(actions, false);
        if let Err(error) = &out.readback {
            pane.text(model.t("成品回读失败", "Could not reopen output"), Tone::Alert);
            pane.message(&error.to_string(), Tone::Muted);
        } else {
            pane.timings(model, out);
        }
        if summary.source_objects > 0 {
            pane.text(
                format!(
                    "{} {}   ·   {} {}",
                    model.t("原样", "Exact"),
                    summary.exact,
                    model.t("近似", "Approximated"),
                    summary.approximated
                ),
                Tone::Normal,
            );
            pane.text(
                format!(
                    "{} {}   ·   {} {}",
                    model.t("丢失", "Lost"),
                    summary.lost,
                    model.t("外观", "Cosmetic"),
                    summary.cosmetic
                ),
                if summary.lost > 0 { Tone::Alert } else { Tone::Muted },
            );
        }
        let i = pane.browse(model, Section::Mapping, model.t("转换明细", "Changes"));
        if let Some(entry) = out.report.entries.get(i) {
            pane.diagnostic(model, &entry.diagnostic);
        }
        let i = pane.browse(model, Section::Encoding, model.t("读写诊断", "Diagnostics"));
        if let Some(diagnostic) = out.diagnostics().nth(i) {
            pane.diagnostic(model, diagnostic);
        }
        pane
    }

    fn timings(&mut self, model: &Model, out: &Product) {
        let i = self.browse(model, Section::Timing, model.t("时间对照", "Timing"));
        let Some(check) = out.comparisons().get(i) else { return };
        let timing = check.timing;
        let name = if check.chart == check.written {
            check.chart.clone()
        } else {
            format!("{} → {}", check.chart, check.written)
        };
        self.text(
            format!("{name}   ·   {}", choices::field(model, check.field)),
            Tone::Normal,
        );
        for (label, before, after) in [
            (model.t("判定", "Judged"), timing.before.judged, timing.after.judged),
            (model.t("假音符", "Fake"), timing.before.fake, timing.after.fake),
        ] {
            self.message(
                &format!("{label} {before} → {after}"),
                if before == after { Tone::Good } else { Tone::Alert },
            );
        }
        if let (Some(start), Some(end)) = (timing.starts, timing.ends) {
            for (label, shift) in [
                (model.t("起点最大偏移", "Max start shift"), start),
                (model.t("终点最大偏移", "Max end shift"), end),
            ] {
                self.message(
                    &format!("{label} {} ms   ·   #{}", shift.signed_milliseconds(), shift.rank),
                    Tone::Muted,
                );
            }
            self.actions(
                vec![
                    (model.t("定位起点", "Go to start"), Command::Preview(Preview::Start)),
                    (model.t("定位终点", "Go to end"), Command::Preview(Preview::End)),
                ],
                false,
            );
        } else {
            self.message(
                model.t(
                    "判定数量不同或没有可比较的音符。",
                    "Different counts or no notes to compare.",
                ),
                Tone::Muted,
            );
        }
    }
}
