// Applies the appearance before the page is drawn, so there is no flash. It is a file
// of its own because the content security policy allows no inline scripts.
(function () {
  var saved;
  try { saved = localStorage.getItem("remvanta.appearance"); } catch (e) { /* private browsing: as the system is set */ }
  if (saved !== "light" && saved !== "dark") saved = window.matchMedia && matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  document.documentElement.dataset.theme = saved;
})();
