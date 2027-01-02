type Asset = { name: string; browser_download_url: string };

// A macOS or Windows button appears on its own once a GitHub release carries the file.
export async function releaseAssets(): Promise<{ mac?: string; windows?: string }> {
  try {
    const res = await fetch("https://api.github.com/repos/AzizovM-doder/brusso/releases/latest", {
      headers: { Accept: "application/vnd.github+json" },
      next: { revalidate: 3600 },
    });
    if (!res.ok) return {};
    const { assets = [] } = (await res.json()) as { assets?: Asset[] };
    const find = (re: RegExp) => assets.find((a) => re.test(a.name))?.browser_download_url;
    return {
      mac: find(/(macos|darwin).*\.(zip|dmg)$|\.dmg$/i),
      windows: find(/windows.*\.(zip|exe|msi)$|\.(exe|msi)$/i),
    };
  } catch {
    return {};
  }
}
