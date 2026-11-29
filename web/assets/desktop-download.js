const repository = "gregorbednov/factory-sim";
const platforms = [
  { file: "Windows-x64.exe", os: "Windows", arch: "x64", label: "Windows x64" },
  { file: "Linux-x64.AppImage", os: "Linux", arch: "x64", label: "Linux x64 (AppImage)" },
  { file: "Linux-arm64.AppImage", os: "Linux", arch: "arm64", label: "Linux ARM64 (AppImage)" },
  { file: "macOS-arm64.dmg", os: "macOS", arch: "arm64", label: "Mac · Apple Silicon" },
  { file: "macOS-x64.dmg", os: "macOS", arch: "x64", label: "Mac · Intel" },
];

const nixos = { os: "NixOS", label: "Установка на NixOS", url: "./nixos/" };

async function detectPlatform() {
  const hints = navigator.userAgentData;
  const ua = navigator.userAgent;
  const platform = hints?.platform || navigator.platform;
  if (hints?.mobile || /Android|iPhone|iPad|iPod|CrOS/i.test(ua)
      || (/Mac/i.test(platform) && navigator.maxTouchPoints > 1)) return {};

  if (/\bNixOS\b/i.test(platform + " " + ua)) return { os: "NixOS" };

  const os = /Mac/i.test(platform) ? "macOS" : /Win/i.test(platform) ? "Windows"
    : /Linux/i.test(platform) ? "Linux" : null;
  if (!os) return {};

  const info = await hints?.getHighEntropyValues?.(["architecture", "bitness", "wow64"]).catch(() => ({}));
  if (info?.architecture) {
    const is64 = info.bitness === "64" || info.wow64;
    if (is64 && info.architecture === "x86") return { os, arch: "x64" };
    if (is64 && info.architecture === "arm") return { os, arch: "arm64" };
  } else if (!hints) {
    if (/aarch64|arm64/i.test(platform + " " + ua)) return { os, arch: "arm64" };
    // Mac browsers can report Intel even on Apple Silicon.
    if (os !== "macOS" && /x86_64|x64|Win64|WOW64|amd64/i.test(platform + " " + ua)) return { os, arch: "x64" };
  }
  return { os };
}

async function releasePackages(url) {
  const response = await fetch(url, {
    credentials: "omit",
  });
  if (!response.ok) return [];
  const release = await response.json();
  const prefix = "Factory-Sim-" + release.tag_name.replace(/^v/, "") + "-";
  return platforms.flatMap(platform => {
    const asset = release.assets.find(asset => asset.state === "uploaded" && asset.name === prefix + platform.file);
    return asset ? [{ ...platform, url: asset.browser_download_url }] : [];
  });
}

function addPicker(link, packages, detected) {
  const recommended = detected.os === "NixOS" ? nixos : packages.find(item => item.os === detected.os && item.arch === detected.arch);
  const group = document.createElement("div");
  group.className = "download-control";
  link.replaceWith(group);
  const picker = document.querySelector("#platform-picker").content.firstElementChild.cloneNode(true);
  const summary = picker.querySelector("summary");
  const caption = summary.querySelector("span");
  if (recommended) {
    link.href = recommended.url;
    link.dataset.platform = recommended.os;
    link.textContent = recommended === nixos ? nixos.label : "Скачать для " + recommended.os;
    if (recommended.os === "Linux") link.append(" (AppImage)");
    link.title = recommended.label;
  }
  if (recommended || !packages.length) {
    group.append(link);
    caption.textContent = "Выбрать другую платформу";
    caption.className = "visually-hidden";
    summary.title = caption.textContent;
  } else if (detected.os === "macOS") {
    summary.dataset.platform = "macOS";
    caption.textContent = "Скачать для macOS";
  }

  const list = picker.querySelector("ul");
  const first = packages.filter(item => item.os === detected.os);
  for (const item of [...first, ...packages.filter(item => item.os !== detected.os), nixos]) {
    const option = document.createElement("a");
    option.href = item.url;
    option.dataset.platform = item.os;
    option.textContent = item.label;
    const row = document.createElement("li");
    row.append(option);
    list.append(row);
  }
  group.append(picker);
  picker.addEventListener("keydown", event => {
    if (event.key === "Escape" && picker.open) {
      picker.open = false;
      summary.focus();
    }
  });
  document.addEventListener("click", event => {
    if (!picker.contains(event.target) || event.target.closest("a")) picker.open = false;
  });
}

// The NixOS guide is local and is available even if the release API fails.
async function latestPackages() {
  for (const url of ["https://api.github.com/repos/" + repository + "/releases/latest", "./assets/desktop-release.json"]) {
    const packages = await releasePackages(url).catch(() => []);
    if (packages.length) return packages;
  }
  return [];
}

const [packages, detected] = await Promise.all([latestPackages(), detectPlatform()]);
for (const link of document.querySelectorAll("[data-desktop-download]")) addPicker(link, packages, detected);
