// Minimal progressive enhancement for the playground forms.
//
// Any <form data-target="#out"> POSTs as urlencoded form data, awaits
// the response, and replaces the inner HTML of the `data-target`
// selector with the response body. The server returns a rendered HTML
// fragment, so no client-side JSON parsing is required. This is the
// same pattern htmx's hx-post + hx-target uses, written by hand so we
// don't have to vendor htmx in v0.1.

(function () {
  "use strict";

  function setBusy(form, busy) {
    var btn = form.querySelector("button[type=submit]");
    if (btn) btn.disabled = busy;
  }

  function attach(form) {
    form.addEventListener("submit", function (ev) {
      ev.preventDefault();
      var targetSel = form.getAttribute("data-target");
      var target = targetSel ? document.querySelector(targetSel) : null;
      if (!target) return;

      setBusy(form, true);
      var data = new FormData(form);
      var body = new URLSearchParams();
      data.forEach(function (v, k) { body.append(k, v); });

      fetch(form.action, {
        method: form.method || "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        credentials: "same-origin",
        body: body.toString(),
      })
        .then(function (r) { return r.text(); })
        .then(function (html) { target.innerHTML = html; })
        .catch(function (err) {
          target.innerHTML =
            '<div class="notice err">request failed: ' +
            String(err).replace(/[<>&]/g, function (c) {
              return c === "<" ? "&lt;" : c === ">" ? "&gt;" : "&amp;";
            }) +
            "</div>";
        })
        .finally(function () { setBusy(form, false); });
    });
  }

  document.querySelectorAll("form[data-target]").forEach(attach);
})();
