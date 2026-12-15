// Attendance page: a "Mark everyone present" button that ticks Present for every student who has no
// mark yet. Without JavaScript the page still works (the button just stays hidden).
(function () {
  "use strict";
  var button = document.querySelector("[data-all-present]");
  if (!button) return;
  button.hidden = false;
  button.addEventListener("click", function () {
    document.querySelectorAll(".mark-row").forEach(function (row) {
      if (row.querySelector("input:checked")) return;
      var present = row.querySelector('input[value="present"]');
      if (present) present.checked = true;
    });
  });
})();
