"""Build GitHub Pages from the English guides with Pandoc and check local links."""

import csv
from html import escape, unescape
from html.parser import HTMLParser
from pathlib import Path
import posixpath
import re
import shutil
from statistics import median
import subprocess
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "site"
OUT = ROOT / "target/site"
HOME = "https://smichea.github.io/trame/"
REPO = "https://github.com/smichea/trame"
NAV = {
    "Get started": [
        ("README.md", "docs/", "Introduction"),
        ("docs/parcel.md", "docs/parcel/", "Rust demo"),
        ("docs/guide-2.0.md", "docs/guide/", "Practical guide"),
    ],
    "Work with Rust": [
        ("docs/workspace.md", "docs/workspace/", "Cargo workspaces"),
        ("docs/rust.md", "docs/rust/", "Rust workflows"),
    ],
    "Write Trame": [
        ("docs/langage.md", "docs/language/", "Numeric contracts"),
        ("docs/environnement.md", "docs/environment/", "Development tools"),
    ],
    "Measurements": [
        ("docs/validation-2.0.md", "docs/measurements/", "2.0 results"),
        ("docs/osage.md", "docs/osage/", "Osage pilot"),
    ],
    "Archive": [
        ("docs/guide.md", "docs/guide-1.0/", "1.0 guide"),
        ("docs/validation-1.0.md", "docs/measurements-1.0/", "1.0 results"),
        ("docs/validation.md", "docs/measurements-0.2/", "0.2 results"),
    ],
}
PAGES = {source: path for group in NAV.values() for source, path, _ in group}


def timings():
    """Summarize the same samples as Cadence, keeping each chart on its own scale."""
    with (ROOT / "docs/editions-osage-2.0.csv").open() as stream:
        samples = list(csv.DictReader(stream))
    rows = []
    before = after = 0
    for package, label in [("osage-geometry", "Geometry"), ("osage-sound-analysis", "Audio analysis")]:
        values = [row for row in samples if row["cas"] == package]
        if len(values) != 9:
            raise ValueError(f"Expected nine samples for {package}")
        full, local = (median(float(row[key]) for row in values) for key in ("avant_ms", "apres_ms"))
        before += full
        after += local
        rows.append(f'<div class="sample"><h3>{label}<small>{100 * (1 - local / full):.2f}% saved</small></h3>')
        for name, value in [("Full Cargo", full), ("Trame local", local)]:
            width = 100 * value / max(full, local)
            rows.append(f'<div>{name}<span style="width:{width:.2f}%"></span><b>{value:,.2f} ms</b></div>')
        rows.append("</div>")
    return {
        "@TIMINGS@": "\n".join(rows),
        "@SAVED@": f"{100 * (1 - after / before):.2f}",
        "@BEFORE@": f"{before / 1000:.2f}",
        "@AFTER@": f"{after / 1000:.2f}",
    }


def link(source, href):
    url = urlsplit(unescape(href))
    if url.scheme or not url.path:
        return href
    path = posixpath.normpath(posixpath.join(posixpath.dirname(source), unquote(url.path)))
    target = ROOT / path
    if not target.exists() or not target.resolve().is_relative_to(ROOT):
        raise ValueError(f"{source} has an invalid link to {href}")
    if path in PAGES:
        dest = "@ROOT@" + PAGES[path]
    elif target.parent == ROOT / "docs" and target.suffix in {".json", ".jsonl", ".csv"}:
        dest = "@ROOT@data/" + target.name
        shutil.copyfile(target, OUT / "data" / target.name)
    else:
        kind = "tree" if target.is_dir() else "blob"
        dest = f"{REPO}/{kind}/main/{path}"
    return escape(dest + ("#" + url.fragment if url.fragment else ""))


def guide(source, highlight_flag):
    md = (ROOT / source).read_text()
    if source == "README.md":
        md = "# Getting started\n\n" + md.split("\n\n", 2)[2]
    body = subprocess.run(
        ["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none", highlight_flag],
        input=md, capture_output=True, check=True, text=True,
    ).stdout
    body = re.sub(r'href="([^"]+)"', lambda m: f'href="{link(source, m[1])}"', body)
    body = body.replace("<table", '<div class="scroll"><table').replace("</table>", "</table></div>")
    title = re.search(r"<h1[^>]*>(.*?)</h1>", body)[1]
    description = re.sub("<[^>]+>", "", re.search(r"<p>(.*?)</p>", body, re.S)[1])
    sidebar = []
    for group, items in NAV.items():
        sidebar.append(f'<b>{group}</b>')
        for name, url, label in items:
            active = ' aria-current="page"' if name == source else ""
            sidebar.append(f'<a{active} href="@ROOT@{url}">{label}</a>')
    headings = re.findall('<h2 id="([^"]+)">(.*?)</h2>', body)
    toc = "".join(f'<a href="#{anchor}">{heading}</a>' for anchor, heading in headings)
    main = f"""
    <main id="main" class="wrap docs">
      <details class="side" open>
        <summary>Guides</summary>
        <nav aria-label="Guides">{"".join(sidebar)}</nav>
      </details>
      <article>
        <a class="source" href="{REPO}/blob/main/{source}">View on GitHub ↗</a>
        {body}
      </article>
      <nav class="toc" aria-label="Sections"><b>On this page</b>{toc}</nav>
    </main>"""
    return unescape(title) + " · Trame", unescape(" ".join(description.split())), main


def write(path, title, description, main):
    page = (SITE / "base.html").read_text()
    for key, value in {
        "TITLE": escape(title), "DESCRIPTION": escape(description),
        "URL": HOME + path, "HOME": HOME, "MAIN": main, "ROOT": "../" * path.count("/") or "./",
    }.items():
        page = page.replace(f"@{key}@", value)
    (OUT / path).mkdir(parents=True, exist_ok=True)
    (OUT / path / "index.html").write_text(page)


class Links(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.links = []
        self.ids = set()
        self.feed(path.read_text())
        self.close()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                if value in self.ids:
                    raise ValueError(f"Duplicate ID {value}")
                self.ids.add(value)
            if key in {"href", "src"}:
                self.links.append(value)


def check():
    pages = {file: Links(file) for file in OUT.rglob("*.html")}
    for file, page in pages.items():
        for href in page.links:
            url = urlsplit(href)
            if url.scheme:
                continue
            target = (file.parent / unquote(url.path)).resolve() if url.path else file
            if target.is_dir():
                target /= "index.html"
            if not target.is_file() or not target.is_relative_to(OUT):
                raise ValueError(f"{file} has a broken link to {href}")
            if url.fragment and unquote(url.fragment) not in pages[target].ids:
                raise ValueError(f"{file} has a broken anchor to {href}")
    print(f"Built {len(pages)} pages and checked {sum(len(p.links) for p in pages.values())} links.")


def build():
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "data").mkdir(parents=True)
    for name in ("style.css", "site.js", "mark.svg", "trace.svg", "social.png"):
        shutil.copyfile(SITE / name, OUT / name)
    main = (SITE / "index.html").read_text()
    for key, value in timings().items():
        main = main.replace(key, value)
    write("", "Trame · Faster Rust tests and a language for native apps",
          "Run fewer tests after a Rust edit. Write Trame to check units and numeric ranges "
          "at compile time. Try both demos and explore the Osage benchmarks.", main)
    help_text = subprocess.check_output(["pandoc", "--help"], text=True)
    flag = "--syntax-highlighting=none" if "--syntax-highlighting" in help_text else "--no-highlight"
    for source, path in PAGES.items():
        write(path, *guide(source, flag))
    (OUT / "sitemap.xml").write_text(
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
        + "".join(f"  <url><loc>{HOME}{path}</loc></url>\n" for path in ["", *PAGES.values()])
        + "</urlset>\n"
    )
    check()


if __name__ == "__main__":
    build()
