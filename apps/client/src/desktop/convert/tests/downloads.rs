//! Save and unpack through the same desktop jobs as the window, then reselect the saved file.

use std::collections::BTreeMap;
use std::path::Path;

use super::*;
use urg_urc::package::ArchiveFiles;
use urg_wasm::LIMITS;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    input: String,
    to: String,
    layout: Target,
    levels: usize,
    args: Vec<String>,
}

impl Case {
    fn reference(&self, cli: &Path, root: &Path, report: &Path) -> Result<ArchiveFiles<fs::File>> {
        ensure!(cli.is_absolute(), "URG_TEST_CLI requires an absolute path");
        let file = root.join(format!("reference.{}", self.to));
        let expected = root.join("reference.json");
        let output = std::process::Command::new(cli)
            .current_dir(root)
            .args(["convert", &self.input, "--as-written", "--to", &self.to, "-o"])
            .arg(&file)
            .arg("--report")
            .arg(&expected)
            .args(&self.args)
            .output()?;
        ensure!(
            output.status.success(),
            "CLI: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json = |path: &Path| -> Result<serde_json::Value> { Ok(serde_json::from_slice(&fs::read(path)?)?) };
        if self.to == "urc" {
            // The CLI emits no mapping report when repacking all charts without adding a playfield.
            ensure!(!expected.try_exists()?, "unexpected CLI report for plain repack");
            let empty = urg_converter::FileReport::new(&urg_converter::Report::default(), &[]);
            ensure!(json(report)? == serde_json::to_value(empty)?, "nonempty repack report");
        } else {
            ensure!(json(report)? == json(&expected)?, "conversion report differs from CLI");
        }
        Ok(ArchiveFiles::open(fs::File::open(file)?, LIMITS)?)
    }

    fn check(&self, model: &mut Model) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let input = model.studio.input.as_ref().context("missing input")?;
        assert_eq!(input.name, self.input);
        fs::write(root.join(&self.input), &input.bytes)?;
        assert!(model.studio.product.is_none());
        model.apply(Action::Convert(Command::Run), false, None)?;
        let studio = &mut model.studio;
        wait(studio)?;
        let product = studio.product.clone().context("missing output")?;
        assert_eq!(product.file.name, format!("URG-Unary.{}", self.to));
        ensure!(product.readback.is_ok(), "failed to read the new package");
        let saved = root.join(FileKind::Chart.name(&product));
        let report = root.join(FileKind::Json.name(&product));
        studio.save(FileKind::Chart, saved.clone())?;
        wait(studio)?;
        studio.save(FileKind::Json, report.clone())?;
        wait(studio)?;
        let unpacked = root.join("unpacked");
        studio.unpack(Side::Output, unpacked.clone())?;
        wait(studio)?;

        let mut package = ArchiveFiles::open(fs::File::open(&saved)?, LIMITS)?;
        let mut names = package.names();
        names.sort();
        assert!(matches!(studio.done, Some(Done::Extracted(n)) if n == names.len() && n > 0));
        // RPE and Phigros JSON share a path. Verify the chart independently of
        // both its extension and the original source stored alongside it.
        if let Some(option) = self.args.windows(2).find(|pair| pair[0] == "--pez-format") {
            let encoding = urg_format_pez::ChartEncoding::from_id(&option[1]).context("unknown PEZ encoding")?;
            let info = urg_format_pez::info::parse("info.yml", &package.read("info.yml")?, &mut Vec::new())?;
            assert_eq!(info["format"], encoding.id());
            assert_eq!(info["chart"], encoding.chart_file());
            let inner = package.read(encoding.chart_file())?;
            assert_eq!(
                urg_wasm::detect(&inner).map(|format| format.name()),
                Some(encoding.id())
            );
        }
        // The ordinary suite needs no other binary. The Linux comparison job supplies a freshly built CLI.
        let mut reference = std::env::var_os("URG_TEST_CLI")
            .map(|cli| self.reference(Path::new(&cli), root, &report))
            .transpose()?;
        if let Some(other) = &reference {
            let mut expected = other.names();
            expected.sort();
            assert_eq!(names, expected);
        }
        for name in &names {
            let bytes = package.read(name)?;
            ensure!(
                fs::read(unpacked.join(name))? == bytes,
                "extracted file differs: {name}"
            );
            if let Some(other) = &mut reference {
                ensure!(other.read(name)? == bytes, "package differs from CLI: {name}");
            }
        }

        let mut window = Model::new(&Options::try_parse_from(["urg-player", "--temporary"])?)?;
        window.open_and_wait(&[saved])?;
        let song = window.song.as_ref().context("could not reopen the saved package")?;
        assert_eq!(song.player.source().document().charts.len(), self.levels);
        assert_eq!(song.player.view().field(), self.layout);
        assert!(song.player.view().report().is_none());
        assert!(song.has_music_at(1.0));
        Ok(())
    }
}

#[test]
fn saved_conversion_cases_reopen_with_their_native_layout_and_music() -> Result<()> {
    let mut cases: BTreeMap<String, Case> = serde_json::from_str(include_str!("../../../../tests/conversion.json"))?;
    let mut model = app("pez")?;
    let mut run = |model: &mut Model, name: &str, choices: &[(Choice, bool)]| -> Result<()> {
        for &(choice, reverse) in choices {
            model.apply(Action::Convert(Command::Change(choice)), reverse, None)?;
        }
        cases
            .remove(name)
            .context("missing case")?
            .check(model)
            .with_context(|| name.to_owned())
    };
    use Choice::*;
    run(
        &mut model,
        "custom",
        &[
            (Original, false),
            (Advanced, false),
            (Flicks, true),
            (Width, true),
            (Width, true),
            (Width, true),
        ],
    )?;
    model.apply(Action::Convert(Command::EditWidth), false, None)?;
    model.studio.edit_width(Edit::SelectAll);
    assert_eq!(model.studio.edit_width(Edit::Insert("1.4275e2")), Change::Modified);
    run(&mut model, "exact", &[])?;
    run(&mut model, "preset", &[(Policy, true), (Policy, true)])?;

    model.apply(Action::Convert(Command::Demo(Sample::Adx)), false, None)?;
    wait(&mut model.studio)?;
    run(&mut model, "presentation-rpe", &[(Policy, true), (Original, false)])?;
    run(&mut model, "presentation-pec", &[(Encoding, false)])?;
    run(&mut model, "presentation", &[(Encoding, false)])?;
    run(&mut model, "presentation-pgr", &[(Encoding, false)])?;
    run(
        &mut model,
        "all-levels",
        &[(Destination, false), (Destination, false), (Difficulty, false)],
    )?;
    assert!(cases.is_empty());
    Ok(())
}
