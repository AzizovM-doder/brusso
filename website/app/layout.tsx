import type { Metadata } from "next";
import { Footer, Nav } from "@/components/Chrome";
import "./globals.css";

export const metadata: Metadata = {
  metadataBase: new URL("https://brusso.vercel.app"),
  applicationName: "Brusso",
  openGraph: { type: "website", siteName: "Brusso", locale: "en_US" },
  twitter: { card: "summary_large_image" },
  title: { default: "Brusso: native API client for .bru collections", template: "%s · Brusso" },
  description:
    "A desktop API client written in Rust. It reads and writes Bruno's .bru and OpenCollection YAML files, with no Electron.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body className="antialiased">
        <Nav />
        <main>{children}</main>
        <Footer />
      </body>
    </html>
  );
}
