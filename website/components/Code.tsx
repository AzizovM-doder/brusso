"use client";

import { useState } from "react";

export function Code({ children }: { children: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="relative my-4 rounded-lg border border-white/10 bg-[#1b130d] text-[#f7ead9]">
      <pre className="overflow-x-auto p-4 pr-20 font-mono text-[13px] leading-6">{children}</pre>
      <button
        type="button"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(children);
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
          } catch {
            // The clipboard can be blocked; the text stays selectable.
          }
        }}
        className="absolute top-2 right-2 rounded border border-white/20 bg-[#1b130d] px-2 py-1 text-xs hover:bg-white/10"
      >
        {copied ? "Copied" : "Copy"}
      </button>
    </div>
  );
}
