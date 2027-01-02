import Link from "next/link";
import { Brand } from "@/components/Brand";
import { REPO } from "@/lib/site";

export function Nav() {
  return (
    <header className="sticky top-0 z-10 border-b border-line bg-paper/90 backdrop-blur">
      <nav className="mx-auto flex h-16 max-w-6xl items-center gap-5 px-5 text-sm">
        <Link href="/" className="mr-auto flex items-center gap-2 text-lg font-semibold">
          <img src="/logo.svg" alt="" width={28} height={28} />
          Brusso
        </Link>
        <Link href="/#features" className="hidden hover:text-accent sm:block">Features</Link>
        <Link href="/docs" className="hover:text-accent">Docs</Link>
        <a href={REPO} className="flex items-center gap-1.5 hover:text-accent">
          <Brand name="github" size={18} />
          GitHub
        </a>
        <Link href="/download" className="rounded-md bg-accent px-3 py-1.5 font-medium text-on-accent">
          Download
        </Link>
      </nav>
    </header>
  );
}

export function Footer() {
  const columns = [
    { title: "Product", links: [["Features", "/#features"], ["Download", "/download"], ["FAQ", "/#faq"]] },
    { title: "Docs", links: [["Getting started", "/docs#getting-started"], ["Install", "/docs#install"], ["All docs", "/docs"]] },
    { title: "Project", links: [["Source code", REPO], ["Issues", `${REPO}/issues`], ["Third-party notices", `${REPO}/blob/main/THIRD_PARTY_NOTICES.md`]] },
  ];
  return (
    <footer className="border-t border-line">
      <div className="mx-auto grid max-w-6xl gap-8 px-5 py-12 text-sm sm:grid-cols-4">
        <div>
          <p className="font-semibold">Brusso</p>
          <p className="mt-2 text-muted">A native desktop API client written in Rust.</p>
        </div>
        {columns.map((c) => (
          <div key={c.title}>
            <p className="font-semibold">{c.title}</p>
            <ul className="mt-2 space-y-1.5 text-muted">
              {c.links.map(([label, href]) => (
                <li key={label}>
                  <Link href={href} className="hover:text-accent">{label}</Link>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
      <p className="mx-auto max-w-6xl px-5 pb-10 text-xs text-muted">
        Brusso is an independent project. It is not affiliated with or endorsed by the Bruno project. Parts of it
        are rewritten in Rust from Bruno&apos;s MIT-licensed source. Logos are trademarks of their owners and only show
        what Brusso runs on and uses. Tux by Larry Ewing, made with The GIMP. Git logo by Jason Long (CC BY 3.0).
      </p>
    </footer>
  );
}
