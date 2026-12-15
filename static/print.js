// Receipt page: the Print button. Without JavaScript, Ctrl+P does the same.
(function () {
  "use strict";
  var button = document.querySelector("[data-print]");
  if (button) button.addEventListener("click", function () { window.print(); });
})();
