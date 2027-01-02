import Link from "next/link";
import { Brand, type BrandName } from "@/components/Brand";
import { Code } from "@/components/Code";
import { REPO } from "@/lib/site";

function Shot({ src, dark, alt }: { src: string; dark?: string; alt: string }) {
  return (
    <picture>
      {dark && <source srcSet={dark} media="(prefers-color-scheme: dark)" />}
      <img src={src} alt={alt} width={1280} height={800} className="h-auto w-full rounded-xl border border-line shadow-xl" />
    </picture>
  );
}

function Feature({ kicker, title, points, children }: { kicker: string; title: string; points: string[]; children: React.ReactNode }) {
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] items-center gap-8 py-12 lg:grid-cols-[2fr_3fr] lg:[&:nth-child(even)>div:first-child]:order-2">
      <div>
        <p className="font-mono text-xs tracking-widest text-accent uppercase">{kicker}</p>
        <h3 className="mt-2 text-2xl font-semibold">{title}</h3>
        <ul className="mt-4 list-disc space-y-2 pl-5 text-muted">
          {points.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      </div>
      <div className="min-w-0">{children}</div>
    </div>
  );
}

const platforms: [BrandName, string][] = [
  ["fedora", "Fedora"],
  ["debian", "Debian"],
  ["ubuntu", "Ubuntu"],
  ["apple", "macOS (soon)"],
  ["windows", "Windows (soon)"],
];

const more = [
  ["Protocols", "HTTP, GraphQL, gRPC (unary and streaming), WebSocket and server-sent events."],
  ["Auth", "Basic, Bearer, API key, Digest, NTLM, AWS v4, OAuth 1, OAuth 2, WSSE and Akamai EdgeGrid."],
  ["Import and export", "Import Postman, OpenAPI, Swagger, Insomnia and WSDL. Export Postman or OpenAPI."],
  ["Mock server", "Answer requests on your own machine from saved examples or an OpenAPI file."],
  ["Secret managers", "Vault, AWS, Azure, Google Cloud and 1Password. Tested only against local stand-ins so far."],
  ["AI assistant", "Optional, with your own key: Anthropic, OpenAI or a compatible server. Not yet tested with a real AI service."],
];

const faq = [
  ["Do I need an account?", "No. Brusso has no sign-up. It opens folders on your computer."],
  [
    "Can I use my Bruno collections?",
    "Yes. Brusso reads and writes both .bru and OpenCollection YAML. It is tested against files written by Bruno's own file library, not side by side with the Bruno app, so check your first saves with Git. Comments starting with # in a YAML file are lost when that file is saved.",
  ],
  [
    "Where are my secrets kept?",
    "Secret variables are stored on your computer in ~/.config/brusso/secrets.json, readable only by your user but not encrypted.",
  ],
  [
    "Is it the same as Bruno?",
    "No. The layout follows Bruno closely, but Brusso is a separate program built with a different UI toolkit, and some parts are still missing or differ.",
  ],
  [
    "Which systems are supported?",
    "Linux on x86_64 has published packages: Fedora, Debian 12 or newer and Ubuntu 24.04 or newer. macOS and Windows downloads are not published yet.",
  ],
];

export default function Home() {
  return (
    <>
      <section className="mx-auto max-w-6xl px-5 pt-20 pb-12 text-center">
        <h1 className="mx-auto max-w-3xl text-4xl font-bold tracking-tight sm:text-6xl">
          Your API collections, in a native app
        </h1>
        <p className="mx-auto mt-6 max-w-2xl text-lg text-muted">
          Brusso is a desktop API client written in Rust. It opens your <code>.bru</code> and OpenCollection YAML files
          directly, with no Electron, no account and no import step.
        </p>
        <div className="mt-8 flex flex-wrap justify-center gap-3">
          <Link href="/download" className="rounded-lg bg-accent px-6 py-3 font-medium text-on-accent">
            Download for Linux
          </Link>
          <Link href="/docs" className="rounded-lg border border-line px-6 py-3 font-medium hover:bg-card">
            Read the docs
          </Link>
        </div>
        <ul className="mt-6 flex flex-wrap items-center justify-center gap-x-6 gap-y-3 text-sm">
          {platforms.map(([logo, label]) => (
            <li key={label} className="flex items-center gap-2">
              <Brand name={logo} size={24} />
              {label}
            </li>
          ))}
        </ul>
        <div className="mt-12">
          <Shot src="/screens/request-light.png" dark="/screens/request-dark.png" alt="Brusso showing a GET request and its JSON response" />
        </div>
      </section>

      <section className="border-y border-line bg-card">
        <ul className="mx-auto grid max-w-6xl gap-4 px-5 py-6 text-center font-mono text-sm sm:grid-cols-4">
          <li className="flex items-center justify-center gap-2"><Brand name="rust" />Rust + GPUI</li>
          <li className="flex items-center justify-center gap-2">.bru and YAML</li>
          <li className="flex items-center justify-center gap-2"><Brand name="git" />Git built in</li>
          <li className="flex items-center justify-center gap-2"><Brand name="linux" />dnf and apt packages</li>
        </ul>
      </section>

      <section id="features" className="mx-auto max-w-6xl px-5 py-16">
        <h2 className="text-3xl font-bold">What you can do with it</h2>

        <Feature
          kicker="Files"
          title="Plain files you own"
          points={[
            "A collection is a folder on your disk.",
            "Saving rewrites only what you changed in a .bru file.",
            "If another program changed the file, Brusso asks before it overwrites.",
          ]}
        >
          <Shot src="/screens/environments.png" alt="Editing environment variables in Brusso" />
        </Feature>

        <Feature
          kicker="Requests"
          title="From REST to GraphQL and gRPC"
          points={[
            "Read a GraphQL schema and get suggestions as you type.",
            "Use variables, environments and inherited auth.",
            "Generate cURL, JavaScript, Python or Go code from a request.",
          ]}
        >
          <Shot src="/screens/graphql.png" alt="GraphQL query suggestions in Brusso" />
        </Feature>

        <Feature
          kicker="Git"
          title="Review and share with Git"
          points={[
            "See changed files and diffs, commit, pull and push from the app.",
            "Switch and merge branches, and pick a side when files conflict.",
            "Brusso uses the git already installed on your computer.",
          ]}
        >
          <ul className="grid grid-cols-2 gap-3 font-mono text-sm sm:grid-cols-4">
            {["Diff", "Stage", "Commit", "Stash", "Pull", "Push", "Branch", "Merge"].map((op) => (
              <li key={op} className="rounded-lg border border-line bg-card px-3 py-4 text-center">{op}</li>
            ))}
          </ul>
        </Feature>

        <Feature
          kicker="Automation"
          title="Test in the app and in CI"
          points={[
            "Write scripts, assertions and tests in JavaScript.",
            "Run a folder or a whole collection, with CSV or JSON data.",
            "Save JSON, JUnit or HTML reports. The exit code tells CI whether it passed.",
          ]}
        >
          <Code>{`brusso run --env local --reporter-junit report.xml`}</Code>
        </Feature>

        <div className="grid gap-4 pt-8 sm:grid-cols-2 lg:grid-cols-3">
          {more.map(([title, text]) => (
            <div key={title} className="rounded-xl border border-line bg-card p-5">
              <h3 className="font-semibold">{title}</h3>
              <p className="mt-2 text-sm text-muted">{text}</p>
            </div>
          ))}
        </div>
      </section>

      <section id="faq" className="mx-auto max-w-3xl px-5 py-12">
        <h2 className="text-3xl font-bold">Questions</h2>
        <div className="mt-6 divide-y divide-line border-y border-line">
          {faq.map(([q, a]) => (
            <details key={q} className="py-4">
              <summary className="cursor-pointer font-medium">{q}</summary>
              <p className="mt-2 text-muted">{a}</p>
            </details>
          ))}
        </div>
      </section>

      <section className="mx-auto max-w-6xl px-5 py-16 text-center">
        <h2 className="text-3xl font-bold">Try it on your own collection</h2>
        <div className="mt-6 flex flex-wrap justify-center gap-3">
          <Link href="/download" className="rounded-lg bg-accent px-6 py-3 font-medium text-on-accent">Download</Link>
          <a href={REPO} className="flex items-center gap-2 rounded-lg border border-line px-6 py-3 font-medium hover:bg-card">
            <Brand name="github" />
            View the source
          </a>
        </div>
      </section>
    </>
  );
}
