import type { Metadata } from "next";
import { Code } from "@/components/Code";
import { docs, type Block } from "@/content/docs";

export const metadata: Metadata = { title: "Docs" };

function inline(text: string) {
  return text.split("`").map((part, i) =>
    i % 2 ? (
      <code key={i} className="rounded bg-card px-1 py-0.5 font-mono text-[0.9em] break-words">{part}</code>
    ) : (
      part
    ),
  );
}

function View({ block }: { block: Block }) {
  if ("p" in block) return <p className="my-3 leading-7">{inline(block.p)}</p>;
  if ("code" in block) return <Code>{block.code}</Code>;
  if ("note" in block)
    return <p className="my-4 rounded-lg border-l-4 border-accent bg-card p-4 text-sm leading-6">{inline(block.note)}</p>;
  if ("list" in block)
    return (
      <ul className="my-3 list-disc space-y-2 pl-5 leading-7">
        {block.list.map((item) => (
          <li key={item}>{inline(item)}</li>
        ))}
      </ul>
    );
  return (
    <div className="my-4 overflow-x-auto">
      <table className="w-full border-collapse text-left text-sm">
        <thead>
          <tr>
            {block.table.head.map((h) => (
              <th key={h} className="border-b border-line py-2 pr-4 font-semibold">{inline(h)}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {block.table.rows.map((row) => (
            <tr key={row.join()}>
              {row.map((cell, i) => (
                <td key={i} className="border-b border-line py-2 pr-4 align-top">{inline(cell)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export default function Docs() {
  const toc = (
    <ul className="space-y-1.5 text-sm text-muted">
      {docs.map((s) => (
        <li key={s.id}>
          <a href={`#${s.id}`} className="hover:text-accent">{s.title}</a>
        </li>
      ))}
    </ul>
  );
  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-10 px-5 py-12 lg:grid-cols-[220px_minmax(0,1fr)]">
      <aside>
        <details className="rounded-lg border border-line p-3 lg:hidden">
          <summary className="cursor-pointer font-medium">On this page</summary>
          <div className="mt-3">{toc}</div>
        </details>
        <nav aria-label="Sections" className="sticky top-24 hidden max-h-[calc(100vh-7rem)] overflow-y-auto lg:block">{toc}</nav>
      </aside>
      <article className="max-w-3xl">
        <h1 className="text-4xl font-bold">Brusso documentation</h1>
        {docs.map((s) => (
          <section key={s.id} id={s.id} className="mt-12">
            <h2 className="text-2xl font-semibold">{s.title}</h2>
            {s.blocks.map((b, i) => (
              <View key={i} block={b} />
            ))}
          </section>
        ))}
      </article>
    </div>
  );
}
