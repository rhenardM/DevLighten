// The page works without this file: every system is then shown one after the other.
const $$ = (s) => [...document.querySelectorAll(s)];
document.documentElement.classList.add("js");
const t = document.documentElement.lang === "en"
  ? { download: "Download for", mac: "Install on Mac", version: (v) => `Version ${v}, free and open source.`, clean: "Clean this example", again: "Start again",
      full: "3.4 GB used by four projects.", cleaned: "2.7 GB freed. The rest has not changed.", copy: "Copy", copied: "Copied" }
  : { download: "Télécharger pour", mac: "Installer sur Mac", version: (v) => `Version ${v}, gratuite et open source.`, clean: "Nettoyer cet exemple", again: "Recommencer",
      full: "3,4 Go occupés par quatre projets.", cleaned: "2,7 Go récupérés. Le reste n'a pas bougé.", copy: "Copier", copied: "Copié" };

const agent = navigator.userAgent;
const mine = /Windows/.test(agent) ? "windows" : /Linux|X11/.test(agent) && !/Android/.test(agent) ? "linux" : "mac";
const tabs = $$(".tabs button");
const language = document.querySelector("#language");
function show(id, focus) {
  $$(".system").forEach((s) => (s.hidden = s.id !== id));
  tabs.forEach((t) => {
    const on = t.dataset.system === id;
    t.setAttribute("aria-selected", on);
    t.tabIndex = on ? 0 : -1;
    if (on && focus) t.focus();
  });
}
const fromHash = () => tabs.some((t) => "#" + t.dataset.system === location.hash) && location.hash.slice(1);
// The other language opens on the system chosen here.
language.onclick = () => { language.hash = fromHash() || ""; };
document.querySelector(".tabs").hidden = false;
show(fromHash() || mine);
addEventListener("hashchange", () => fromHash() && show(fromHash()));
tabs.forEach((t, i) => {
  t.onclick = () => { show(t.dataset.system); history.replaceState(null, "", "#" + t.dataset.system); };
  t.onkeydown = (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (step) show(tabs[(i + step + tabs.length) % tabs.length].dataset.system, true);
  };
});

const names = { mac: "Mac", windows: "Windows", linux: "Linux" };
const main = document.querySelector("#download");
if (mine === "mac") {
  // On a Mac the command avoids the warning that the .dmg file causes.
  main.textContent = t.mac;
  main.href = "#mac";
} else {
  main.textContent = `${t.download} ${names[mine]}`;
  main.dataset.file = { windows: "-setup.exe", linux: ".deb" }[mine];
}
// Direct links to the files of the latest version. If this fails, links keep opening the download page.
fetch("https://api.github.com/repos/rhenardM/DevLighten/releases/latest")
  .then((r) => (r.ok ? r.json() : Promise.reject()))
  .then((release) => {
    $$("[data-file]").forEach((a) => {
      const file = release.assets.find((x) => x.name.endsWith(a.dataset.file));
      if (file) a.href = file.browser_download_url;
    });
    document.querySelector("#version").textContent = t.version(release.tag_name.slice(1));
  })
  .catch(() => {});

const disk = document.querySelector(".disk"), sweep = document.querySelector("#sweep"), state = document.querySelector("#state");
sweep.onclick = () => {
  const clean = disk.classList.toggle("clean");
  sweep.textContent = clean ? t.again : t.clean;
  state.textContent = clean ? t.cleaned : t.full;
};

$$("pre[data-copy]").forEach((pre) => {
  const b = document.createElement("button");
  b.className = "copy"; b.textContent = t.copy;
  b.onclick = () => navigator.clipboard.writeText(pre.querySelector("code").textContent.trim()).then(() => {
    b.textContent = t.copied; setTimeout(() => (b.textContent = t.copy), 1500);
  });
  pre.append(b);
});
