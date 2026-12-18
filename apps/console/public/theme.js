// Applies the saved appearance before the page is drawn, so there is no flash. It is a file
// of its own because the server's content security policy does not allow inline scripts.
try {
  var saved = localStorage.getItem("remvanta.appearance");
  if (saved === "light" || saved === "dark") document.documentElement.dataset.theme = saved;
} catch (e) {}
