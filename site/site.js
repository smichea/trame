function compare(section, update) {
  const panel = document.getElementById(section);
  if (!panel) return;
  const choices = panel.querySelector(".choices");
  const buttons = choices.querySelectorAll("button");
  const explanation = panel.querySelector(".explanation");
  const original = explanation.cloneNode(true);
  choices.hidden = false;
  for (const button of buttons) {
    button.addEventListener("click", () => {
      for (const item of buttons) item.setAttribute("aria-pressed", String(item === button));
      const message = update(panel, button.dataset.alternate === "true");
      if (message) explanation.textContent = message;
      else explanation.replaceChildren(...original.cloneNode(true).childNodes);
    });
  }
}

compare("demo", (panel, bug) => {
  panel.querySelector("#grams").textContent = bug ? "500" : "501";
  panel.querySelector("#failures").textContent = bug ? "2 failures" : "0 failures";
  panel.querySelector(".results").classList.toggle("failed", bug);
  for (const result of panel.querySelectorAll(".test strong")) {
    result.textContent = bug ? "Fail" : "Pass";
  }
  if (bug) return "The fee at 500 g jumps from 390 to 650 cents. Both selected tests fail, including one in checkout. The full suite finds the same two failures.";
});

compare("language", (panel, unsafe) => {
  panel.querySelector("#guard").hidden = unsafe;
  panel.querySelector("#accepted").hidden = unsafe;
  panel.querySelector("#rejected").hidden = !unsafe;
  if (unsafe) return "Without a guard, a caller could spend 101 triangles out of 100. The compiler rejects the function because −1 falls outside the declared range.";
});

const guides = document.querySelector(".side");
if (guides) {
  const desktop = matchMedia("(min-width: 891px)");
  guides.open = desktop.matches;
  desktop.addEventListener("change", () => { guides.open = desktop.matches; });
}

if (navigator.clipboard) {
  for (const pre of document.querySelectorAll("article pre")) {
    const box = document.createElement("div");
    box.className = "snippet";
    const copy = document.createElement("button");
    copy.textContent = "Copy";
    copy.type = "button";
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(pre.textContent.trimEnd());
        copy.textContent = "Copied";
      } catch {
        copy.textContent = "Select manually";
      }
      setTimeout(() => { copy.textContent = "Copy"; }, 1800);
    });
    pre.replaceWith(box);
    box.append(copy, pre);
  }
}
