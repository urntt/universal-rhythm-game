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
