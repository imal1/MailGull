"""Use Cargo's argument separator to preserve spaces in source paths."""
import os
from pathlib import Path


def release_flags():
    if "CARGO_ENCODED_RUSTFLAGS" in os.environ:
        flags = os.environ["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        flags = os.environ.get("RUSTFLAGS", "").split()
    flags = [f for f in flags if f]
    home = Path.home()
    cargo = Path(os.environ.get("CARGO_HOME", home / ".cargo"))
    root = Path(__file__).resolve().parents[1]
    for source, alias in ((home, "/build/home"), (cargo, "/cargo"), (root, "/mailgull")):
        # Later, more specific prefixes take precedence in rustc.
        for path in dict.fromkeys((source.absolute(),source.resolve())):
            flag = f"--remap-path-prefix={path}={alias}"
            if path != path.parent and flag not in flags:
                flags.append(flag)
    return "\x1f".join(flags)


if __name__ == "__main__":
    print(release_flags())
