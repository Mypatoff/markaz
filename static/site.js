// The centre's website: the moving banner at the top. Every few seconds it shows the next slide
// (the bars underneath fill up like a timer). Arrows, the bars, swiping and the keyboard move it by
// hand. It waits while the mouse is over it (or a button in it has focus) and then goes on from where
// it stopped; the pause button stops it until pressed again. It does not move by itself for people
// who asked their device for less motion. Without JavaScript the first slide simply stays.
(function () {
  "use strict";
  var root = document.querySelector("[data-slider]");
  if (!root) return;
  var slides = Array.prototype.slice.call(root.querySelectorAll(".slide"));
  var dots = Array.prototype.slice.call(root.querySelectorAll(".slider-dot"));
  if (slides.length < 2) return;

  var DELAY = 6000; // keep in step with the 6s bar animation in site.css
  var calm = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var pauseButton = root.querySelector("[data-pause]");
  var index = 0;
  var paused = calm;
  var resting = false;
  // The clock: how long the current slide still has, so a rest goes on where it stopped.
  var timer = null;
  var startedAt = 0;
  var left = DELAY;

  root.classList.add("js");

  function stopClock() {
    if (!timer) return;
    clearTimeout(timer);
    timer = null;
    left = Math.max(0, left - (Date.now() - startedAt));
  }

  // Bring the classes (which drive the bar) and the clock in line with paused / resting.
  function update() {
    var waiting = resting || document.hidden;
    root.classList.toggle("running", !paused);
    root.classList.toggle("paused", paused);
    root.classList.toggle("resting", waiting);
    if (paused || waiting) {
      stopClock();
    } else if (!timer) {
      startedAt = Date.now();
      timer = setTimeout(function () {
        timer = null;
        show(index + 1);
      }, left);
    }
  }

  // Start the active bar from zero (the browser restarts an animation when its class comes back).
  function restartBar() {
    clearTimeout(timer);
    timer = null;
    left = DELAY;
    root.classList.remove("running");
    void root.offsetWidth;
  }

  function show(i) {
    index = (i + slides.length) % slides.length;
    slides.forEach(function (slide, k) {
      var on = k === index;
      slide.classList.toggle("active", on);
      if (on) slide.removeAttribute("aria-hidden");
      else slide.setAttribute("aria-hidden", "true");
    });
    dots.forEach(function (dot, k) {
      dot.classList.toggle("active", k === index);
      dot.classList.toggle("done", k < index);
      if (k === index) dot.setAttribute("aria-current", "true");
      else dot.removeAttribute("aria-current");
    });
    restartBar();
    update();
  }

  function labelPause() {
    if (!pauseButton) return;
    var key = paused ? "data-label-play" : "data-label-pause";
    pauseButton.setAttribute("aria-label", pauseButton.getAttribute(key));
  }

  dots.forEach(function (dot, k) {
    dot.addEventListener("click", function () { show(k); });
  });
  root.querySelector("[data-prev]").addEventListener("click", function () { show(index - 1); });
  root.querySelector("[data-next]").addEventListener("click", function () { show(index + 1); });
  if (pauseButton) {
    pauseButton.addEventListener("click", function () {
      paused = !paused;
      labelPause();
      if (!paused) restartBar(); // going again: this slide gets its full time
      update();
    });
  }
  function rest(on) {
    resting = on;
    update();
  }
  root.addEventListener("mouseenter", function () { rest(true); });
  root.addEventListener("mouseleave", function () { rest(false); });
  root.addEventListener("focusin", function () { rest(true); });
  root.addEventListener("focusout", function (e) {
    if (!root.contains(e.relatedTarget)) rest(false);
  });
  document.addEventListener("visibilitychange", update);
  root.addEventListener("keydown", function (e) {
    if (e.key === "ArrowLeft") show(index - 1);
    if (e.key === "ArrowRight") show(index + 1);
  });

  // Swipe on phones.
  var startX = null;
  root.addEventListener("touchstart", function (e) { startX = e.touches[0].clientX; }, { passive: true });
  root.addEventListener("touchend", function (e) {
    if (startX === null) return;
    var dx = e.changedTouches[0].clientX - startX;
    if (Math.abs(dx) > 50) show(index + (dx < 0 ? 1 : -1));
    startX = null;
  });

  labelPause();
  show(0);
})();
