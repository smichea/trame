const choices = document.querySelector(".choices");
if (choices) {
  const buttons = choices.querySelectorAll("button");
  const explain = document.getElementById("explain");
  const equivalent = explain.textContent;
  choices.hidden = false;
  for (const button of buttons) {
    button.addEventListener("click", () => {
      const bug = button.dataset.bug === "true";
      for (const item of buttons) item.setAttribute("aria-pressed", String(item === button));
      document.getElementById("grams").textContent = bug ? "500" : "501";
      document.getElementById("failures").textContent = bug ? "2 failures" : "0 failures";
      document.querySelector(".results").classList.toggle("failed", bug);
      for (const result of document.querySelectorAll(".test strong")) {
        result.textContent = bug ? "Fail" : "Pass";
      }
      explain.textContent = bug
        ? "The fee at 500 g jumps from 390 to 650 cents. Both selected tests fail, including one in checkout. The full suite finds the same two failures."
        : equivalent;
    });
  }
}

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
