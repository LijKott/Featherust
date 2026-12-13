# Port rules

Behavior the port must keep exactly, learned from corrections. Every agent prompt rust-anything writes includes these rules. Edit them by hand, or add one with `rust-anything rules --add`.

- Match the original byte for byte (stdout, stderr, exit code, files, HTTP requests) under Python 3.14; argparse text included.
- Find the toolkit root with pycompat::root() (WEIGHTLESS_ROOT, else the nearest weightless/ checkout above the binary or the current directory); never hardcode paths.
- HTTP clients honor HTTP_PROXY/http_proxy/NO_PROXY exactly as Python urllib does.
