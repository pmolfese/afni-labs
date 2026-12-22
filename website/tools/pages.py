"""Build a static guide from reviewed browser files, never from local fixtures."""
import argparse
import hashlib
from html.parser import HTMLParser
from pathlib import Path
import subprocess
from urllib.parse import urlsplit

SITE = Path(__file__).resolve().parents[1]
FILES = set("""
index.html style.css mark.svg README.md parcel-weights.md reverse-lookups.md
coordinates.js cortex.js cortical.js deoblique.js functional.js guide.js
icosahedron.js obliquity-code.js obliquity.js roi.js sampling-code.js
sampling-wasm.js sampling.js subjects.js surfaces.js symbols.js thd.js workflows.js
tools/check_map_search.py tools/check_reverse_precision.py tools/compare.py
tools/coordinates.py tools/cortical.py tools/deoblique.py tools/export.rs
tools/functional.py tools/functional.rs tools/icosahedron.py tools/import_suma.py
tools/index.py tools/mask_brain.py tools/nifti_forms.py tools/obliquity.py
tools/pair.py tools/parcels.py tools/phantom.py tools/processing.py tools/roi.py
tools/roi_weights.py tools/sampling.py tools/sampling-wasm/lib.rs tools/starter.py
tools/starter.rs tools/subjects.py tools/surfaces.py tools/thd.py examples/roi_weights.rs
""".split())
for name in """
automask coordinates cortical_map dataset deoblique detrend fdr functional_141
map_icosahedron map_pair map_roi map_subjects mask nearest nifti_forms obliquity
sample_volume series surface_data surface_map ttest vertex_search
""".split():
    FILES.update((f"examples/{name}.c", f"examples/{name}.rs"))

REPO_ONLY = set("""
.gitignore Cargo.toml Cargo.lock snapshots.sha256 tools/pages.py
tools/sampling-wasm/Cargo.toml tools/sampling-wasm/Cargo.lock
""".split())


class CheckLinks(HTMLParser):
    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key in ("src", "href") and value:
                url = urlsplit(value)
                if not url.scheme and url.path and url.path not in FILES:
                    raise ValueError(f"Unpackaged link in index.html: {value}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory outside website/")
    output = parser.parse_args().output.resolve()
    if output == SITE or SITE in output.parents:
        parser.error("choose a directory outside website/")
    # Only include named JavaScript snapshots with reviewed checksums.
    snapshots = {}
    for line in (SITE / "snapshots.sha256").read_text().splitlines():
        digest, name = line.split()
        if Path(name).name != name or not name.endswith(".js") or name in FILES:
            raise ValueError(f"Invalid snapshot: {name}")
        snapshots[name] = digest
    FILES.update(snapshots)
    tracked = subprocess.check_output(["git", "ls-files", "-z", "--", "."], cwd=SITE)
    diff = set(tracked.decode().split("\0")[:-1]) ^ (FILES | REPO_ONLY)
    if diff:
        raise ValueError(f"Unexpected or missing guide files in Git: {sorted(diff)}")
    CheckLinks().feed((SITE / "index.html").read_text())
    output.mkdir()
    for name in sorted(FILES):
        source = SITE / name
        if source.resolve() != source or not source.is_file():
            raise ValueError(f"Missing file or symlink: {name}")
        data = source.read_bytes()
        if name in snapshots and hashlib.sha256(data).hexdigest() != snapshots[name]:
            raise ValueError(f"Review changes to {name} before publication")
        target = output / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    print(f"Packaged {len(FILES)} files including {len(snapshots)} verified snapshots.")


if __name__ == "__main__":
    main()
