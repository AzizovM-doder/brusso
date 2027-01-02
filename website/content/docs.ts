export type Block =
  | { p: string }
  | { code: string }
  | { list: string[] }
  | { table: { head: string[]; rows: string[][] } }
  | { note: string };

export type DocSection = { id: string; title: string; blocks: Block[] };

export const docs: DocSection[] = [
  {
    id: "install",
    title: "Install",
    blocks: [
      {
        p: "Linux packages are published for x86_64 only: Fedora, Debian 12 or newer, and Ubuntu 24.04 or newer. Updates arrive through your package manager.",
      },
      { p: "Fedora:" },
      {
        code: `sudo curl -fsSLo /etc/yum.repos.d/brusso.repo https://azizovm-doder.github.io/brusso/rpm/brusso.repo
sudo dnf install brusso`,
      },
      { p: "Debian and Ubuntu:" },
      {
        code: `sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources https://azizovm-doder.github.io/brusso/deb/brusso.sources
sudo apt update && sudo apt install brusso`,
      },
      {
        p: "If you installed an earlier copy with `./install.sh`, run `./install.sh uninstall` first. Otherwise the old copy in `~/.local/bin` keeps starting instead of the packaged one.",
      },
      {
        note: "There is no published download for macOS or Windows yet. On those systems you would have to build Brusso from source.",
      },
    ],
  },
  {
    id: "build-from-source",
    title: "Build from source",
    blocks: [
      {
        p: "You need Rust 1.94.1 or newer and a few system libraries. On Ubuntu or Debian:",
      },
      {
        code: `sudo apt install build-essential pkg-config cmake libxkbcommon-dev \\
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \\
  libfontconfig-dev libfreetype-dev libvulkan1 mesa-vulkan-drivers`,
      },
      { p: "On Fedora (these package names have not been tested):" },
      {
        code: `sudo dnf install gcc gcc-c++ pkgconf-pkg-config cmake libxkbcommon-devel \\
  libxkbcommon-x11-devel wayland-devel libxcb-devel libX11-devel \\
  fontconfig-devel freetype-devel vulkan-loader mesa-vulkan-drivers`,
      },
      { p: "Then, in the repository folder, build and open the demo collection:" },
      {
        code: `cargo build --release -p brusso-ui
./target/release/brusso examples/demo-collection`,
      },
      {
        p: "The first build takes several minutes. If you run out of memory, add `-j 2`. On Linux, `./install.sh` builds Brusso and adds it to your applications menu without `sudo`; `./install.sh uninstall` removes it and keeps your collections and settings.",
      },
    ],
  },
  {
    id: "getting-started",
    title: "Getting started",
    blocks: [
      {
        list: [
          "Choose Open collection on the start page and pick a collection folder, a workspace (`workspace.yml`), or a folder that contains collections.",
          "If you already use Bruno, Open what Bruno has adds the collections and workspaces Bruno has open. Brusso reads Bruno's preferences and never writes to them.",
          "Click a request in the sidebar, choose an environment at the top right, and press `Ctrl+Enter` to send.",
          "Press `Ctrl+S` to save. Brusso writes to the same files you opened.",
        ],
      },
      {
        p: "You can also open a collection from a terminal with `brusso path/to/collection`. To start from nothing, use the `+` button above the sidebar and choose Create collection, then press `Ctrl+N` for a new request.",
      },
      {
        p: "The repository's demo collection has a `demo` environment that sends to `jsonplaceholder.typicode.com`, a public test server.",
      },
    ],
  },
  {
    id: "requests",
    title: "Requests",
    blocks: [
      {
        p: "A request has tabs for Params, Body, Headers, Auth, Vars, Script, Assert, Tests, Docs and Settings. Settings covers URL encoding, redirects and the timeout. A new request can be HTTP, GraphQL, WebSocket or gRPC, or be read from a `curl` command.",
      },
      {
        table: {
          head: ["Part", "Supported"],
          rows: [
            ["Methods", "`GET`, `POST`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `OPTIONS`"],
            [
              "Body",
              "`json`, `text`, `xml`, `sparql`, `graphql`, `formUrlEncoded`, `multipartForm`, `file`",
            ],
            [
              "Auth",
              "`basic`, `bearer`, `apikey`, `digest`, `ntlm`, `awsv4`, `oauth1`, `oauth2`, `wsse`, `akamai-edgegrid`, or `inherit` from the folder or collection",
            ],
            [
              "OAuth 2 grants",
              "client credentials, password, authorization code (with PKCE), implicit; tokens can be refreshed",
            ],
            ["Response views", "Pretty, Raw, and Preview for images and simple HTML (no CSS or JavaScript)"],
            [
              "Generate code",
              "cURL, JavaScript (fetch, axios), Python, Go; Digest, NTLM, AWS v4, OAuth and binary files are left out",
            ],
          ],
        },
      },
      {
        p: "For file fields in a multipart body, relative paths start at the collection folder, and several files in one field are separated with `|`. Files are read fully into memory when sent. On Linux the file picker needs `xdg-desktop-portal`; without it, type the path.",
      },
      {
        p: "A response can be saved to a file or kept as an example inside the request file. History lists the last 200 requests and stores the URL as written, with `{{variables}}` and not their values. Cookies can be viewed, added and removed.",
      },
      {
        p: "Proxy and certificates, in the menu of the collection bar, sets a proxy (HTTP, HTTPS or SOCKS) and client certificates (PEM, or PFX/P12) per collection. They apply to HTTP, WebSocket and gRPC. Passwords there are saved as plain text in the collection file, so use a `{{variable}}`.",
      },
      {
        note: "Digest, NTLM, AWS v4 and OAuth 1 were checked against the standards' published examples, not real servers. Proxies and certificates were tested only with local servers.",
      },
      {
        note: "A multipart request in someone else's collection can point to a file outside the collection folder. Check the file paths before you send it.",
      },
    ],
  },
  {
    id: "variables",
    title: "Variables and environments",
    blocks: [
      {
        p: "Write `{{name}}` in a URL, header or body. Names are highlighted in the URL and body, and red means the variable has no value. Variables can come from the request, folder, collection, environment or a global environment that all collections share.",
      },
      {
        list: [
          "Environments: edit them with `Ctrl+E`. One environment can extend another.",
          "`{{process.env.NAME}}` reads from the collection's `.env` file only, not from your system environment.",
          "`{{$guid}}`, `{{$randomEmail}}` and similar names produce generated values.",
          "`{{?name}}` asks you for a value before sending.",
          "Selected response text can be saved into a variable.",
        ],
      },
      {
        note: "Secret variables are stored unencrypted in `~/.config/brusso/secrets.json`. On Linux and macOS the file is readable only by your user. Bruno encrypts its secrets, so values from Bruno have to be entered once more in Brusso.",
      },
    ],
  },
  {
    id: "scripts-and-tests",
    title: "Scripts and tests",
    blocks: [
      {
        p: "Requests, folders and collections can have pre-request and post-response scripts and tests, written in JavaScript. Assertions need no code.",
      },
      {
        code: `test("returns a user", () => {
  expect(res.getStatus()).to.equal(200);
});
bru.setVar("userId", res.getBody().id);`,
      },
      {
        list: [
          "Objects: `bru`, `req`, `res`, `test`, `expect`, `assert` and `console`.",
          "`bru.sendRequest` and `bru.runRequest` send other requests; `bru.sleep` waits.",
          "`require` loads `chai`, `lodash`, `crypto-js`, `moment`, `uuid`, `nanoid`, a small `axios` replacement, and `.js` or `.json` files from the collection.",
          "`bru.setEnvVar` lasts until you close Brusso and is not written to the environment file.",
          "Not available: other npm packages, `jsonSchema`, `bru.visualize`, `res.jq`, `bru.cookies.jar()` and `req.onFail`.",
        ],
      },
      {
        note: "Scripts run in a sandbox and cannot read files outside the collection, but they can send requests. A script in an untrusted collection can send your variables and secrets elsewhere. Read it before you press Send, or turn scripts off in Preferences.",
      },
    ],
  },
  {
    id: "runner-and-cli",
    title: "Runner and command line",
    blocks: [
      {
        p: "Choose Run on a collection or folder to send all its requests and see the test results. The runner takes a CSV or JSON data file, a number of iterations, and saves JSON, JUnit or HTML reports. Scripts can steer it with `bru.setNextRequest`, `bru.runner.skipRequest` and `bru.runner.stopExecution`.",
      },
      { p: "The same runner works in a terminal or in CI:" },
      {
        code: `cd my-collection
brusso run --env local --csv-file-path users.csv --reporter-junit report.xml
brusso run users -r --bail --reporter-html report.html`,
      },
      {
        table: {
          head: ["Option", "What it does"],
          rows: [
            ["`--env NAME`, `--global-env NAME`", "Choose the environment"],
            ["`--env-var NAME=VALUE`", "Set or replace a variable; can be repeated"],
            ["`-r`", "Include the folders inside the given folders"],
            ["`--csv-file-path`, `--json-file-path`", "One iteration per row or object"],
            ["`--iteration-count N`, `--delay MS`", "Repeat the run; pause between requests"],
            ["`--bail`", "Stop at the first failure"],
            ["`--tags`, `--exclude-tags`, `--tests-only`", "Filter the requests"],
            ["`--insecure`, `--cacert FILE`, `--noproxy`", "TLS and proxy settings"],
            ["`--reporter-json`, `--reporter-junit`, `--reporter-html`", "Write a report to a file"],
            ["`--reporter-skip-body`, `--reporter-skip-all-headers`", "Leave bodies or headers out of reports"],
          ],
        },
      },
      {
        p: "`brusso run --help` lists every option. The exit code is `0` when everything passed and `1` when a request, assertion or test failed; problems with the command itself, such as an unknown environment, give other non-zero codes.",
      },
      {
        p: "The command line can be built without the desktop libraries: `cargo build --release -p brusso-run` creates `target/release/brusso-cli`. In CI, pass secrets with `--env-var`.",
      },
      {
        note: "Reports mask secret variables, `.env` values and the `Authorization` and `Cookie` headers. A response body can still contain a token, so check a report before sharing it or use `--reporter-skip-body`.",
      },
    ],
  },
  {
    id: "collections",
    title: "Collections and file formats",
    blocks: [
      {
        p: "Brusso reads and writes both of Bruno's formats: `.bru` files (with `bruno.json`) and OpenCollection YAML (with `opencollection.yml`). New collections are created as YAML. Brusso cannot convert a `.bru` collection to YAML yet.",
      },
      {
        list: [
          "Several collections can be open together. Requests and folders can be created, renamed, cloned, deleted and dragged to a new place within their collection.",
          "Folders and collections have their own headers, auth, variables, scripts, tests and docs, which requests inherit.",
          "In `.bru` files, blocks you did not change stay exactly as they were, including ones Brusso does not know.",
          "If another program changed or deleted the file, Brusso asks whether to overwrite it or reload before saving.",
        ],
      },
      {
        note: "In a YAML file, `#` comments are lost when Brusso saves a change to that file. YAML support was tested with files from Bruno's own file library, not with the Bruno application.",
      },
    ],
  },
  {
    id: "import-export",
    title: "Import and export",
    blocks: [
      {
        table: {
          head: ["Direction", "Formats"],
          rows: [
            [
              "Import",
              "Postman collections (v2.0, v2.1) and environments, OpenAPI 3, Swagger 2, Insomnia (v4, v5), WSDL 1.1",
            ],
            ["Export", "Postman v2.1, OpenAPI 3 (YAML or JSON)"],
          ],
        },
      },
      {
        p: "Import with `Ctrl+O` or the `+` button above the sidebar. An imported collection becomes a new YAML collection. Export with Share in the collection's right-click menu.",
      },
      {
        list: [
          "Saved response examples are not imported.",
          "Only common `pm.*` script calls are translated; the rest are listed for you.",
          "Secret environment values are not copied.",
          "OpenAPI keeps one request per path and method.",
          "WSDL schemas stored in other files are not read.",
        ],
      },
      {
        note: "An exported collection contains tokens and passwords that were typed directly into it. Insomnia import was tested with sample files, not with a real Insomnia export.",
      },
    ],
  },
  {
    id: "protocols",
    title: "SSE, WebSocket, gRPC and GraphQL",
    blocks: [
      {
        list: [
          "Server-sent events: a `text/event-stream` response is shown as it arrives. Stop ends it and keeps what was received.",
          "WebSocket: connect, send messages saved in the request file, and read the message log. Binary messages can be received but not sent.",
          "gRPC: methods come from a `.proto` file (no `protoc` needed) or from server reflection (v1). Unary calls and all three kinds of streaming work, with metadata. Use `grpc://` without TLS and `grpcs://` with TLS.",
          "GraphQL: Schema loads the schema from the server. Pick fields and arguments to build a query, or use the suggestions while typing (`Ctrl+Space`). Queries are not checked for errors in the editor.",
        ],
      },
      { note: "These protocols were tested against local test servers only." },
    ],
  },
  {
    id: "git",
    title: "Git",
    blocks: [
      {
        p: "Choose Git in the collection's right-click menu. You can view diffs, stage and discard changes, commit, stash, pull, push, switch or create branches, and merge. For a conflicted file you choose Mine or Theirs, or abort the merge. You can also clone a collection from the start page.",
      },
      {
        p: "Brusso uses the `git` program on your computer and never asks for a password, so a private remote needs an SSH key or a credential helper. Files such as `.env`, `.pem`, `.key`, `.p12` and `.pfx` are highlighted and left out of Stage all.",
      },
      {
        note: "Committing and pulling run the repository's Git hooks, as they do in a terminal. Be careful with repositories you do not trust. Git support was tested with a local remote, not with GitHub.",
      },
    ],
  },
  {
    id: "mock-docs-apps",
    title: "Mock server, docs and apps",
    blocks: [
      {
        p: "The mock server answers from the response examples saved in your requests, or from an OpenAPI or Swagger file. It listens only on `127.0.0.1` and matches the method and path. Start it from the collection's right-click menu or a terminal:",
      },
      {
        code: `brusso mock . --port 4000 --delay 200
brusso mock --openapi api.yaml`,
      },
      {
        p: "If a request has several examples, send the `x-mock-response-name` or `x-mock-response-code` header to choose one. Rules based on the body or headers are not supported yet.",
      },
      {
        p: "Generate docs writes the collection as a single HTML page without JavaScript. Secret variables are not written, and typed-in token, password and key values in headers and variables are masked.",
      },
      { code: "brusso docs generate -o api.html --envs local" },
      {
        p: "Apps are your own HTML pages on top of a request or collection, using Bruno's `window.bru.ctx`. Bruno shows them inside its window; Brusso opens them in your browser.",
      },
      {
        note: "Request bodies and examples go into generated docs unchanged, so read the page before sharing it.",
      },
      {
        note: "An app from an untrusted collection can send requests with your secrets and pass the responses on. Open only code you trust. Apps were tested in a simulated browser page, not in a real browser.",
      },
    ],
  },
  {
    id: "secret-managers",
    title: "Secret managers",
    blocks: [
      {
        p: "Brusso can read secrets from HashiCorp Vault, AWS Secrets Manager, Azure Key Vault, Google Cloud Secret Manager and 1Password (which needs the `op` command-line tool). Choose an environment, then Secret manager in the menu of the collection bar.",
      },
      {
        p: "The environment file holds only the names. Values stay in memory and are used as `{{name.key}}`, or `{{name}}` for 1Password. Access keys live in a separate `KEY=value` file outside the collection:",
      },
      { code: "brusso run --env prod --secrets-env-file ~/prod-secrets.env" },
      {
        note: "Once a collection has a keys file, every secret its environment names is fetched, including names that arrive with a `git pull`, and scripts can read them.",
      },
      {
        note: "Secret managers have not been tested with real accounts, only with local stand-in servers.",
      },
    ],
  },
  {
    id: "ai-assistant",
    title: "AI assistant",
    blocks: [
      {
        p: "Write with AI, in the Script, Tests and Docs tabs, drafts text that you can review before it replaces or joins yours. Nothing is saved until you press `Ctrl+S`. It works with your own key for Anthropic or OpenAI, or with an OpenAI-compatible server such as Ollama.",
      },
      {
        p: "Suggestions while typing are off by default. When turned on, press `Tab` to accept one. Each suggestion is a request billed to your key.",
      },
      {
        p: "The provider receives the method, URL, header names, body, current text and, if you tick it, the last response. Header and query values, auth settings and secret variables are not sent. A token typed directly into the body or URL path is sent.",
      },
      {
        note: "A key entered in Brusso is stored unencrypted in `~/.config/brusso/ai.json`. You can use `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` instead. The assistant has not been tested with a real AI service, only with a local stand-in server.",
      },
    ],
  },
  {
    id: "shortcuts",
    title: "Keyboard shortcuts",
    blocks: [
      { p: "On macOS, use `Cmd` in place of `Ctrl`." },
      {
        table: {
          head: ["Keys", "Action"],
          rows: [
            ["`Ctrl+Enter`", "Send the request"],
            ["`Ctrl+S`, `Ctrl+Shift+S`", "Save, save all tabs"],
            ["`Ctrl+N`", "New request"],
            ["`Ctrl+O`", "Import a collection"],
            ["`Ctrl+W`, `Ctrl+Shift+W`", "Close the tab, close all tabs"],
            ["`Ctrl+Shift+T`", "Reopen the last closed tab"],
            ["`Ctrl+1` to `Ctrl+8`, `Ctrl+9`", "Go to a tab by position, go to the last tab"],
            ["`Ctrl+Shift+[`, `Ctrl+Shift+]`", "Previous tab, next tab"],
            ["`Ctrl+[`, `Ctrl+]`", "Move the tab left, right"],
            ["`Ctrl+K`", "Search requests in all open collections"],
            ["`Ctrl+F`", "Search the sidebar"],
            ["`Ctrl+E`", "Edit environments"],
            ["`Ctrl+J`", "Put the response beside or below the request"],
            ["`Ctrl+\\`", "Show or hide the sidebar"],
            ["`Ctrl+T`", "Open the built-in terminal"],
            ["`Alt+Shift+F`", "Prettify the body"],
            ["`Ctrl+,`", "Preferences"],
            ["`Ctrl+=`, `Ctrl+-`, `Ctrl+0`", "Zoom in, zoom out, reset"],
          ],
        },
      },
    ],
  },
  {
    id: "differences",
    title: "Differences from Bruno",
    blocks: [
      {
        p: "Brusso is a separate program, not affiliated with or endorsed by Bruno. Parts of it are rewritten in Rust from Bruno's source code, which is under the MIT License. These are the differences most likely to matter:",
      },
      {
        list: [
          "On a redirect to another host, Brusso drops the `Authorization` header unless the request sets `forwardAuthorizationHeader: true`. Bruno keeps it by default.",
          "OAuth 2 sign-in opens in your system browser, and the callback URL must look like `http://localhost:PORT/...`.",
          "Saved secrets are not encrypted.",
          "Apps open in the browser instead of inside the window.",
          "Dragging in the sidebar works only within one collection.",
          "Report files are close to Bruno's but not identical.",
          "Small visual differences are possible, because the window is drawn with GPUI and not with HTML.",
        ],
      },
    ],
  },
  {
    id: "known-limits",
    title: "Known limits",
    blocks: [
      {
        list: [
          "No published packages for macOS, Windows or ARM Linux.",
          "The interface was tested on virtual X11 and Wayland displays, not on a real GNOME desktop.",
          "The system file pickers (Browse, Save response to file, Save report) have not been tested.",
          "Brusso asks about unsaved changes when you close its window, but not when it is killed or you log out.",
          "No rules in the mock server, and no line-by-line resolution of Git conflicts.",
          "Import and export were compared with Bruno's own converters, not with Postman.",
        ],
      },
    ],
  },
];
