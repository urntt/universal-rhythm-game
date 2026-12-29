"""Check downloads from the offline converter against an independently run workspace CLI."""

import json
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile

from playwright.sync_api import Page, expect


def download(button):
    with button.page.expect_download() as pending:
        button.tap()
    return pending.value


def compare_report(actual: Path, reference: Path, *, mapping: bool):
    report = json.loads(actual.read_bytes())
    if not mapping:
        # The CLI emits no report for a plain repack. The UI still offers a report with no mapping changes.
        assert not reference.exists()
        assert report["entries"] == [] and report["by_code"] == {}, report
        assert report["summary"] and all(n == 0 for n in report["summary"].values()), report
        assert report["diagnostics"] == [], report
        return 0
    expected = json.loads(reference.read_bytes())
    assert set(report) == set(expected), (list(report), list(expected))
    for key, value in expected.items():
        if key == "entries":
            assert len(report[key]) == len(value), "Different number of mapping changes"
            for index, entry in enumerate(value):
                assert report[key][index] == entry, (index, report[key][index], entry)
        else:
            assert report[key] == value, (key, report[key], value)
    return len(report["entries"])


def compare_files(page: Page, actual: Path, reference: Path):
    # ZIP entry order and compression can differ. Check paths and bytes, including media and the embedded source.
    with ZipFile(reference) as expected, ZipFile(actual) as saved:
        names = sorted(expected.namelist())
        assert names and len(names) == len(set(names)), names
        assert sorted(saved.namelist()) == names, (saved.namelist(), names)
        page.locator("#converted").get_by_role("button", name="Unpack output").tap()
        extracted = page.locator("#extracted")
        expect(extracted.locator("li button")).to_have_count(len(names))
        for name in names:
            data = expected.read(name)
            assert saved.read(name) == data, ("saved package", name)
            item = download(extracted.get_by_role("button", name=name, exact=True))
            assert item.suggested_filename == name.split("/")[-1], item.suggested_filename
            assert item.path().read_bytes() == data, ("unpacked file", name)
    return len(names)


def compare_phira(binary: Path, cli: Path, source: Path, case, package: Path):
    """Load only this test's verified Unary downloads, with an explicitly supplied local probe."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tests" / "player-checks"))
    try:
        import probe
    finally:
        sys.path.pop(0)

    # Repeat the actual conversion up to the point where PEZ encoding begins.
    rules = list(case["args"])
    index = rules.index("--pez-format")
    codec = rules[index + 1]
    del rules[index:index + 2]
    rules.remove("--keep-source")
    folder = package.parent
    before = folder / "before.json"
    probe.run(cli, folder, "convert", source, "--as-written", "--to", "urc", "--playfield", case["layout"],
              *rules, "-o", before)
    result = probe.unary_result(json.loads(before.read_bytes()), codec, package, binary)
    print(f"Phira {codec}: {result['events']} notes, {result['fake']} fake, peak {result['peak_ms']} ms", flush=True)


def run(page: Page, samples: Path, cli: Path, root: Path, preview, phira: Path | None = None):
    form = page.locator("#convert")
    source = page.locator("#files")
    result = form.locator("#converted")

    def field(label):
        return form.get_by_role("combobox", name=label, exact=True)

    cases = json.loads(Path(__file__).with_name("conversion.json").read_bytes())

    def check(label):
        case = cases.pop(label)
        source_path = samples / case["input"]
        extension, layout = case["to"], case["layout"]
        directory = root / label
        directory.mkdir()
        reference = directory / ("reference." + extension)
        report = directory / "reference.json"
        subprocess.run([
            cli, "convert", source_path, "--as-written", "--to", extension, "-o", reference, "--report", report,
            *case["args"],
        ], cwd=directory, check=True, timeout=60)
        expect(result).to_have_count(0)
        command = "Pack and check" if extension == "urc" else "Convert and check"
        form.get_by_role("button", name=command, exact=True).tap()
        expect(result).to_contain_text("File vs. pre-encoding timing.")
        package = download(result.get_by_role("button", name="Save file"))
        assert package.suggested_filename == "Unary." + extension, package.suggested_filename
        actual = directory / package.suggested_filename
        package.save_as(actual)
        downloaded = download(result.get_by_role("button", name="JSON report"))
        assert downloaded.suggested_filename == package.suggested_filename + ".report.json"
        changes = compare_report(downloaded.path(), report, mapping=extension != "urc")
        count = compare_files(page, actual, reference)
        if extension == "pez" and phira:
            compare_phira(phira, cli, source_path, case, actual)
        if extension == "urc":
            with ZipFile(actual) as archive:
                assert len(json.loads(archive.read("urc.json"))["charts"]) == case["levels"]

        # Select the downloaded bytes again. The in-memory preview alone could mask a stale or incomplete download.
        page.locator('nav a[href="#library"]').tap()
        page.locator("#library").wait_for()
        source.set_input_files(actual)
        preview(page, layout)
        print(f"{label}: {count} files match in both downloads, {changes} changes, reopened as {layout}.", flush=True)
        page.locator('nav a[href="#convert"]').tap()
        result.wait_for()
        return actual

    form.get_by_role("button", name="Choose chart and media").wait_for()
    source.set_input_files(samples / cases["custom"]["input"])
    expect(field("Format")).to_have_value("adx")
    keep = form.get_by_role("checkbox", name="Keep original chart")
    keep.check()
    form.get_by_text("Mapping details", exact=True).tap()
    field("Flick").select_option("tap")
    form.get_by_label("Lane width", exact=True).fill("1.5e2")
    custom = check("custom")
    width = form.get_by_label("Lane width", exact=True)
    expect(width).to_have_value("1.5e2")
    width.fill("1.4275e2")
    exact = check("exact")
    field("Strategy").select_option("gameplay")
    preset = check("preset")
    with ZipFile(custom) as left, ZipFile(exact) as middle, ZipFile(preset) as right:
        chart = next(name for name in left.namelist() if name.endswith("maidata.txt"))
        assert left.read(chart) != middle.read(chart), "The sample must distinguish preset and exact widths"
        assert left.read(chart) != right.read(chart), "The sample must distinguish the two mappings"

    source.set_input_files(samples / cases["presentation"]["input"])
    expect(field("Format")).to_have_value("pez")
    field("Difficulty").select_option("remaster")
    field("Strategy").select_option("presentation")
    keep.check()
    # Cycle through all four encodings without reloading the source. RPE and
    # Phigros JSON even share a file name, so the package bytes must change.
    expect(field("Inner format")).to_have_value("rpe")
    rpe = check("presentation-rpe")
    field("Inner format").select_option("pec")
    check("presentation-pec")
    field("Inner format").select_option("pbc")
    check("presentation")
    field("Inner format").select_option("pgr")
    official = check("presentation-pgr")
    with ZipFile(rpe) as left, ZipFile(official) as right:
        assert left.read("chart.json") != right.read("chart.json")

    field("Format").select_option("urc-archive")
    form.get_by_role("checkbox", name="All difficulties").check()
    expect(field("Add playfield")).to_have_value("")
    check("all-levels")
    assert not cases, cases
