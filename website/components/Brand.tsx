// Official marks, from Devicon (MIT). They stay the property of their owners.
const dark = new Set(["apple", "rust", "github"]);

export type BrandName = "linux" | "apple" | "windows" | "fedora" | "debian" | "ubuntu" | "rust" | "git" | "github";

export function Brand({ name, size = 20 }: { name: BrandName; size?: number }) {
  return (
    <img
      src={`/logos/${name}.${name === "linux" ? "png" : "svg"}`}
      alt=""
      width={size}
      height={size}
      className={`inline-block shrink-0 object-contain ${dark.has(name) ? "dark:invert" : ""}`}
      style={{ width: size, height: size }}
    />
  );
}
