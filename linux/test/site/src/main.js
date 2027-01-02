// Says what becomes of it to the server of pages.sh, for its checks.
const say = (what) => fetch(`http://localhost:8000/said?${encodeURIComponent(what)}`, { mode: "no-cors" });

const rooms = ["Gull", "Tern", "Heron", "Plover", "Curlew", "Sandpiper", "Avocet", "Dunlin", "Knot", "Ruff", "Wigeon"];
document.querySelector("#rooms").innerHTML = rooms
  .map((room, at) => `<article><h2>${room}</h2><p>Room ${at + 1}, with a view of the water.</p></article>`)
  .join("");

say(`load ${location.search} ${navigator.userAgent.includes("iPhone") ? "phone" : "computer"} ${innerWidth}`);
say(`dark ${matchMedia("(prefers-color-scheme: dark)").matches}`);
let still;
addEventListener("scroll", () => {
  clearTimeout(still);
  still = setTimeout(() => say(`scroll ${Math.round(scrollY)}`), 200);
});
addEventListener("keydown", (event) => say(`key ${event.key}`));
document.querySelector("#book").addEventListener("submit", (event) => {
  event.preventDefault();
  say(`name ${document.querySelector("#name").value}`);
  say(`confirm ${confirm("Book the room for 2 nights?")}`);
});

// All of this is to be refused.
const tried = {
  camera: () => navigator.mediaDevices.getUserMedia({ video: true }),
  microphone: () => navigator.mediaDevices.getUserMedia({ audio: true }),
  place: () => new Promise((yes, no) => navigator.geolocation.getCurrentPosition(yes, no)),
  notifications: async () => (await Notification.requestPermission()) === "granted" || Promise.reject(),
  clipboard: () => navigator.clipboard.readText(),
  window: async () => open("https://example.com/opened") ?? Promise.reject(),
  app: async () => void (location.href = "mphant://pair/AQ"),
};
if (location.search === "?ask") {
  for (const [what, ask] of Object.entries(tried)) {
    Promise.resolve()
      .then(ask)
      .then(() => say(`${what} allowed`), () => say(`${what} refused`));
  }
}

// Where the pointer finds what it is to click on.
const spots = () => {
  for (const spot of ["#own", "#web", "#name", "article h2"]) {
    const { left, top, height } = document.querySelector(spot).getClientRects()[0];
    say(`spot ${spot.split(" ").at(-1)} ${Math.round(left + 20)} ${Math.round(top + height / 2)}`);
  }
};
document.fonts.ready.then(spots);

import.meta.hot?.on("vite:afterUpdate", () => {
  say("live");
  setTimeout(spots, 300);
});
