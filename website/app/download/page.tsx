import type { Metadata } from "next";
import Link from "next/link";
import { Brand, type BrandName } from "@/components/Brand";
import { Code } from "@/components/Code";
import { releaseAssets } from "@/lib/release";
import { DEBIAN, FEDORA, REPO } from "@/lib/site";

export const metadata: Metadata = { title: "Download" };

function Soon({ name, logo, url }: { name: string; logo: BrandName; url?: string }) {
  return (
    <div className="rounded-xl border border-line bg-card p-6">
      <h2 className="flex items-center gap-3 text-xl font-semibold">
        <Brand name={logo} size={28} />
        {name}
      </h2>
      {url ? (
        <a href={url} className="mt-4 inline-block rounded-lg bg-accent px-5 py-2.5 font-medium text-on-accent">
          Download for {name}
        </a>
      ) : (
        <>
          <p className="mt-2 font-medium text-accent">Coming soon</p>
          <p className="mt-2 text-sm text-muted">
            There is no published download yet. You can <Link href="/docs#build-from-source" className="underline">build from source</Link>.
          </p>
        </>
      )}
    </div>
  );
}

export default async function Download() {
  const { mac, windows } = await releaseAssets();
  return (
    <div className="mx-auto max-w-3xl px-5 py-16">
      <h1 className="text-4xl font-bold">Download Brusso</h1>
      <p className="mt-4 text-muted">
        Linux packages come from Brusso&apos;s own signed repository, so updates arrive with your system updates.
      </p>

      <h2 id="linux" className="mt-10 flex items-center gap-3 text-2xl font-semibold">
        <Brand name="linux" size={32} />
        Linux (x86_64)
      </h2>
      <h3 className="mt-6 flex items-center gap-2 font-medium">
        <Brand name="fedora" />
        Fedora
      </h3>
      <Code>{FEDORA}</Code>
      <h3 className="mt-6 flex items-center gap-2 font-medium">
        <Brand name="debian" />
        <Brand name="ubuntu" />
        Debian 12+ and Ubuntu 24.04+
      </h3>
      <Code>{DEBIAN}</Code>
      <p className="text-sm text-muted">
        Then start it from your applications menu or run <code>brusso</code>.
      </p>

      <div className="mt-10 grid gap-4 sm:grid-cols-2">
        <Soon name="macOS" logo="apple" url={mac} />
        <Soon name="Windows" logo="windows" url={windows} />
      </div>

      <p className="mt-10 text-sm text-muted">
        All the code is on <a href={REPO} className="underline">GitHub</a>.
      </p>
    </div>
  );
}
