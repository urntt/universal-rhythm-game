"""Validate and render cargo-about and Rust library notices without embedding the build machine's paths."""

from html.parser import HTMLParser


class LicenseText(HTMLParser):
    """Retain the Rust standard library's notices as plain text, including link destinations."""

    def __init__(self):
        super().__init__()
        self.parts = []
        self.link = None

    def handle_starttag(self, tag, attrs):
        if tag == "a":
            self.link = dict(attrs).get("href", "")

    def handle_endtag(self, tag):
        if tag == "a" and self.link and not self.link.startswith("#"):
            self.parts.append(f" ({self.link})")
            self.link = None
        elif tag in ("br", "li", "p", "h1", "h2", "h3", "div", "tr", "pre"):
            self.parts.append("\n")

    def handle_data(self, data):
        self.parts.append(data)


def third_party_notices(report, library):
    sections = []
    plain = LicenseText()
    plain.feed(library)
    plain.close()
    if not "".join(plain.parts).strip():
        raise ValueError("Missing Rust library notices")
    sections.append("".join(plain.parts))
    sections.append("Third-party Rust dependencies")

    def package(item):
        return item["name"] + " " + item["version"]

    expected = {package(item["package"]) for item in report["crates"]}
    covered = set()
    blocks = []
    for license_info in report["licenses"]:
        names = sorted({package(item["crate"]) for item in license_info["used_by"]})
        license_text = license_info["text"].strip()
        if not names or not license_text:
            raise ValueError("Incomplete third-party license entry")
        covered.update(names)
        blocks.append(license_info["id"] + "\n" + ", ".join(names) + "\n\n" + license_text)
    if not covered or covered != expected:
        raise ValueError("Third-party license list does not match the dependency list")
    sections.extend(sorted(blocks))
    return "\n\n".join(section.strip() for section in sections) + "\n"

# Limit these additional choices to the audio dependencies of the two player distributions.
PLAYER_AUDIO_CRATES = (
    "symphonia", "symphonia-bundle-flac", "symphonia-bundle-mp3", "symphonia-codec-aac",
    "symphonia-codec-pcm", "symphonia-codec-vorbis", "symphonia-core", "symphonia-format-isomp4",
    "symphonia-format-ogg", "symphonia-format-riff",
    "symphonia-metadata", "symphonia-utils-xiph",
)


def player_license_config(base, *additional_rules):
    lines = [base.strip()]
    for rules in ({"MPL-2.0": PLAYER_AUDIO_CRATES}, *additional_rules):
        for license_id, libraries in rules.items():
            for library in libraries:
                lines.extend((f"[{library}]", f'accepted = ["{license_id}"]'))
    return "\n".join(lines) + "\n"


def player_notices(report, library):
    packages = [row["package"] for row in report["crates"]]
    if not set(PLAYER_AUDIO_CRATES) <= {package["name"] for package in packages}:
        raise ValueError("Player audio dependency inventory is incomplete")
    links = set()
    for package in packages:
        if package["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError("Expected third-party dependencies from the Cargo registry")
        links.add("https://crates.io/crates/{name}/{version}".format(**package))
    return third_party_notices(report, library) + "\nRust crate sources\n\n" + "\n".join(sorted(links)) + "\n"
