for (const code of document.querySelectorAll(".install-guide pre > code")) {
  const pre = code.parentElement;
  const block = document.createElement("div");
  block.className = "copy-block";
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = "Копировать";
  const status = document.createElement("span");
  status.className = "visually-hidden";
  status.setAttribute("role", "status");
  pre.replaceWith(block);
  block.append(pre, button, status);

  let reset;
  button.addEventListener("click", async () => {
    clearTimeout(reset);
    let message = "Скопировано";
    try {
      await navigator.clipboard.writeText(code.textContent);
    } catch {
      const selection = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(code);
      selection.removeAllRanges();
      selection.addRange(range);
      if (document.execCommand("copy")) selection.removeAllRanges();
      else message = "Выделено — скопируйте";
    }
    status.textContent = button.textContent = message;
    reset = setTimeout(() => {
      button.textContent = "Копировать";
      status.textContent = "";
    }, 2200);
  });
}
