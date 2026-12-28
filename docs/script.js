// The page works without this file: every system is then shown one after the other.
const $$ = (s) => [...document.querySelectorAll(s)];
document.documentElement.classList.add("js");

const agent = navigator.userAgent;
const mine = /Windows/.test(agent) ? "windows" : /Linux|X11/.test(agent) && !/Android/.test(agent) ? "linux" : "mac";
const tabs = $$(".tabs button");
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
main.textContent = `Télécharger pour ${names[mine]}`;
main.dataset.file = { mac: ".dmg", windows: "-setup.exe", linux: ".deb" }[mine];
// Direct links to the files of the latest version. If this fails, links keep opening the download page.
fetch("https://api.github.com/repos/rhenardM/DevLighten/releases/latest")
  .then((r) => (r.ok ? r.json() : Promise.reject()))
  .then((release) => {
    $$("[data-file]").forEach((a) => {
      const file = release.assets.find((x) => x.name.endsWith(a.dataset.file));
      if (file) a.href = file.browser_download_url;
    });
    document.querySelector("#version").textContent = `Version ${release.tag_name.slice(1)}, gratuite et open source.`;
  })
  .catch(() => {});

const disk = document.querySelector(".disk"), sweep = document.querySelector("#sweep"), state = document.querySelector("#state");
sweep.onclick = () => {
  const clean = disk.classList.toggle("clean");
  sweep.textContent = clean ? "Recommencer" : "Nettoyer cet exemple";
  state.textContent = clean ? "2,7 Go récupérés. Le reste n'a pas bougé." : "3,4 Go occupés par quatre projets.";
};

$$("pre[data-copy]").forEach((pre) => {
  const b = document.createElement("button");
  b.className = "copy"; b.textContent = "Copier";
  b.onclick = () => navigator.clipboard.writeText(pre.querySelector("code").textContent.trim()).then(() => {
    b.textContent = "Copié"; setTimeout(() => (b.textContent = "Copier"), 1500);
  });
  pre.append(b);
});
