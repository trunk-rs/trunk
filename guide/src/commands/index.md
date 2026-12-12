# Commands

Trunk ships with a set of CLI commands to help you in your development workflows.

## build

`trunk build` runs a cargo build targeting the wasm32 instruction set, runs `wasm-bindgen` on the built WASM, and spawns
asset build pipelines for any assets defined in the target `index.html`.

Trunk leverages Rust's powerful concurrency primitives for maximum build speeds & throughput.

## watch

`trunk watch` does the same thing as `trunk build`, but also watches the filesystem for changes, triggering new builds
as changes are detected.

## serve

`trunk serve` does the same thing as `trunk watch`, but also spawns a web server.

By default, the server listens on the local loopback interface at port `8080`. To make it available
on your local network, bind to a suitable address, for example:

```sh
trunk serve --address 0.0.0.0
```

The serve-specific options are:

| Option | Environment variable | Description |
| --- | --- | --- |
| `-a, --address <ADDRESS>` | `TRUNK_SERVE_ADDRESS` | Addresses to serve on; defaults to local loopback. |
| `-A, --prefer-address-family <ipv4\|ipv6>` | `TRUNK_SERVE_PREFER_ADDRESS_FAMILY` | Address family to prefer when looking up addresses. |
| `-p, --port <PORT>` | `TRUNK_SERVE_PORT` | Server port; defaults to `8080`. |
| `--alias <ALIAS>` | `TRUNK_SERVE_ALIAS` | Additional aliases to serve on. |
| `--disable-address-lookup[=BOOL]` | `TRUNK_SERVE_DISABLE_ADDRESS_LOOKUP` | Disable lookup of serving addresses during startup. |
| `--open[=BOOL]` | `TRUNK_SERVE_OPEN` | Open a browser tab after the initial build. |
| `--no-autoreload[=BOOL]` | `TRUNK_SERVE_NO_AUTORELOAD` | Disable automatic browser reloading. |
| `--no-error-reporting[=BOOL]` | `TRUNK_SERVE_NO_ERROR_REPORTING` | Disable build-error reporting in the browser. |
| `--no-spa[=BOOL]` | `TRUNK_SERVE_NO_SPA` | Disable the fallback to `index.html` for missing files. |
| `--ws-protocol <ws\|wss>` | `TRUNK_SERVE_WS_PROTOCOL` | Protocol used by the auto-reload WebSocket connection. |
| `--ws-base <PATH>` | `TRUNK_SERVE_WS_BASE` | Path of the Trunk WebSocket endpoint; defaults to the serve base. |
| `--tls-key-path <PATH>` | `TRUNK_SERVE_TLS_KEY_PATH` | PEM private key used to enable TLS. |
| `--tls-cert-path <PATH>` | `TRUNK_SERVE_TLS_CERT_PATH` | PEM certificate used to enable TLS. |
| `--serve-base <PATH>` | `TRUNK_SERVE_SERVE_BASE` | Base path from which the application is served; defaults to the public URL. |
| `--disable-csp[=BOOL]` | — | Disable the Content-Security-Policy header. |

The development server can also proxy requests to a backend:

| Option | Environment variable | Description |
| --- | --- | --- |
| `--proxy-backend <URL>` | `TRUNK_SERVE_PROXY_BACKEND` | URL of the backend to proxy requests to. |
| `--proxy-rewrite <URI>` | `TRUNK_SERVE_PROXY_REWRITE` | URI path to accept and rewrite before proxying; requires `--proxy-backend`. |
| `--proxy-ws` | `TRUNK_SERVE_PROXY_WS` | Enable WebSocket proxying; requires `--proxy-backend`. |
| `--proxy-insecure` | `TRUNK_SERVE_PROXY_INSECURE` | Accept invalid TLS certificates from the backend; requires `--proxy-backend`. |
| `--proxy-no-system-proxy` | `TRUNK_SERVE_PROXY_NO_SYSTEM_PROXY` | Bypass the system proxy when connecting to the backend. |
| `--proxy-no-redirect` | `TRUNK_SERVE_PROXY_NO_REDIRECT` | Do not automatically follow backend redirects. |

`trunk serve` also accepts the watch and build options. Run `trunk serve --help` for the complete,
current option list and defaults, or see [`trunk watch`](#watch) and [`trunk build`](#build).

## clean

`trunk clean` cleans up any build artifacts generated from earlier builds.

## config show

`trunk config show` prints out Trunk's current config, before factoring in CLI arguments. Nice for testing & debugging.

## tools show

`trunk tools show` prints out information about tools required by trunk and the project. It shows which tools are
expected and which are found. 

## shell completions

`trunk completions <SHELL>` generate shell completions for your shell to stdout supported shell: `bash`, `elvish`, `fish`, `power-shell`, `zsh`
