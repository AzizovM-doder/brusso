import type { MetadataRoute } from "next";

export default function manifest(): MetadataRoute.Manifest {
  return {
    name: "Brusso",
    short_name: "Brusso",
    description: "A native desktop API client written in Rust.",
    start_url: "/",
    display: "browser",
    background_color: "#fbf6ec",
    theme_color: "#a63a0a",
    icons: [
      { src: "/icon-192.png", sizes: "192x192", type: "image/png" },
      { src: "/icon-512.png", sizes: "512x512", type: "image/png" },
    ],
  };
}
