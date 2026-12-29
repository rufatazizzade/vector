//! Static HTML/JS fixture pages for browser automation torture tests.

/// Index page linking to every fixture route.
pub const INDEX_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    h1 { font-size: 1.5rem; margin-bottom: 0.5rem; }
    p { color: #52525b; }
    ul { list-style: none; padding: 0; display: grid; gap: 0.75rem; }
    a { display: block; padding: 0.75rem 1rem; border: 1px solid #d4d4d8; border-radius: 6px; text-decoration: none; color: #18181b; }
    a:hover { background: #f4f4f5; }
    code { color: #2563eb; font-size: 0.9rem; }
  </style>
</head>
<body>
  <main>
    <h1>Vector Browser Test Fixtures</h1>
    <p>Deterministic local pages for CDP, DOM snapshot, action verification, and replay tests.</p>
    <ul>
      <li><a href="/checkout"><strong>Checkout Form</strong> — <code>/checkout</code> (email validation, disabled-to-enabled submit, order summary, terms/privacy)</a></li>
      <li><a href="/delayed"><strong>Delayed &amp; Animated Controls</strong> — <code>/delayed</code> (300ms async mount + CSS slide-in button)</a></li>
      <li><a href="/overlay"><strong>Modal Overlay</strong> — <code>/overlay</code> (blocking dialog until dismissed)</a></li>
      <li><a href="/shadow"><strong>Shadow DOM</strong> — <code>/shadow</code> (open shadow root with labeled input and button)</a></li>
      <li><a href="/iframe"><strong>Embedded Iframe</strong> — <code>/iframe</code> (hosts <code>/iframe-child</code> form)</a></li>
      <li><a href="/spa"><strong>Single-Page App</strong> — <code>/spa</code> (client-side view switching without reload)</a></li>
      <li><a href="/auth/login"><strong>Auth Flow</strong> — <code>/auth/login</code> &rarr; <code>/auth/dashboard</code> (cookie-based session)</a></li>
      <li><a href="/api/health"><strong>Health Check API</strong> — <code>/api/health</code> (JSON status endpoint)</a></li>
    </ul>
  </main>
</body>
</html>
"#;

/// Realistic checkout form with email validation, disabled->enabled submit, order summary, and legal links.
pub const CHECKOUT_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Checkout — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 820px; margin: 2rem auto; padding: 0 1rem; color: #18181b; background: #fafafa; }
    .layout { display: grid; grid-template-columns: 1.4fr 1fr; gap: 1.5rem; align-items: start; }
    .card { background: #ffffff; border: 1px solid #e4e4e7; border-radius: 8px; padding: 1.5rem; }
    h1 { font-size: 1.4rem; margin-top: 0; }
    h2 { font-size: 1.05rem; margin-top: 0; }
    label { display: block; font-size: 0.9rem; font-weight: 600; margin-bottom: 0.35rem; }
    input[type="email"] { width: 100%; box-sizing: border-box; padding: 0.65rem 0.75rem; border: 1px solid #d4d4d8; border-radius: 6px; font-size: 0.95rem; }
    button { margin-top: 1rem; width: 100%; padding: 0.75rem 1rem; border: none; border-radius: 6px; font-size: 0.95rem; font-weight: 600; background: #2563eb; color: #ffffff; cursor: pointer; }
    button:disabled { background: #94a3b8; cursor: not-allowed; }
    .summary-row { display: flex; justify-content: space-between; padding: 0.45rem 0; border-bottom: 1px solid #f4f4f5; font-size: 0.92rem; }
    .summary-total { display: flex; justify-content: space-between; padding-top: 0.75rem; font-weight: 700; font-size: 1rem; }
    .legal { margin-top: 1rem; font-size: 0.82rem; color: #52525b; }
    .legal a { color: #2563eb; }
    #confirmation { display: none; margin-top: 1rem; padding: 0.9rem; border-radius: 6px; background: #ecfdf5; border: 1px solid #6ee7b7; color: #065f46; }
  </style>
</head>
<body>
  <main class="layout">
    <section class="card" aria-labelledby="checkout-heading">
      <h1 id="checkout-heading">Complete your order</h1>
      <form id="checkout-form" novalidate>
        <label for="work-email">Work email</label>
        <input id="work-email" name="work-email" type="email" autocomplete="email" placeholder="alex@company.com" required>
        <button id="submit-order" type="submit" disabled>Pay $49.00</button>
      </form>
      <div id="confirmation" role="status" aria-live="polite"></div>
      <p class="legal">
        By continuing, you agree to the
        <a href="#terms">Terms of Service</a>
        and
        <a href="#privacy">Privacy Policy</a>.
      </p>
    </section>

    <aside class="card" aria-labelledby="summary-heading">
      <h2 id="summary-heading">Order summary</h2>
      <div class="summary-row">
        <span>Vector Pro (Monthly)</span>
        <span>$49.00</span>
      </div>
      <div class="summary-row">
        <span>Tax</span>
        <span>$0.00</span>
      </div>
      <div class="summary-total">
        <span>Total due today</span>
        <span>$49.00</span>
      </div>
    </aside>
  </main>

  <section id="terms" style="margin-top: 2rem; font-size: 0.85rem; color: #52525b;">
    <h2>Terms of Service</h2>
    <p>Demo fixture terms for local testing only.</p>
  </section>
  <section id="privacy" style="margin-top: 1rem; font-size: 0.85rem; color: #52525b;">
    <h2>Privacy Policy</h2>
    <p>No data leaves this local fixture server.</p>
  </section>

  <script>
    (function () {
      const emailInput = document.getElementById("work-email");
      const submitBtn = document.getElementById("submit-order");
      const form = document.getElementById("checkout-form");
      const confirmation = document.getElementById("confirmation");

      function isValidEmail(value) {
        const trimmed = value.trim();
        return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed);
      }

      emailInput.addEventListener("input", function () {
        submitBtn.disabled = !isValidEmail(emailInput.value);
      });

      form.addEventListener("submit", function (event) {
        event.preventDefault();
        if (!isValidEmail(emailInput.value)) {
          return;
        }
        submitBtn.disabled = true;
        confirmation.style.display = "block";
        confirmation.textContent = "Order confirmed for " + emailInput.value.trim() + " (#VEC-1001).";
      });
    })();
  </script>
</body>
</html>
"##;

/// Page with a button mounted after 300ms and an animated slide-in button.
pub const DELAYED_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Delayed &amp; Animated — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    .stage { margin: 1.5rem 0; padding: 1.25rem; border: 1px solid #e4e4e7; border-radius: 8px; }
    button { padding: 0.65rem 1rem; border: none; border-radius: 6px; background: #2563eb; color: #ffffff; font-weight: 600; cursor: pointer; }
    @keyframes slideIn {
      from { transform: translateX(-240px); opacity: 0.1; }
      to { transform: translateX(0); opacity: 1; }
    }
    .slide-in { animation: slideIn 450ms ease-out forwards; }
    #delayed-status { margin-top: 1rem; font-weight: 600; color: #065f46; }
  </style>
</head>
<body>
  <main>
    <h1>Delayed and Animated Controls</h1>
    <section class="stage" aria-label="Delayed button area">
      <h2>300ms Delayed Mount</h2>
      <div id="delayed-mount">Waiting for button...</div>
    </section>

    <section class="stage" aria-label="Animated button area">
      <h2>Slide-in Animated Button</h2>
      <button id="slide-btn" class="slide-in" type="button">Confirm Animated Action</button>
    </section>

    <p id="delayed-status" role="status" aria-live="polite"></p>
  </main>

  <script>
    (function () {
      const mount = document.getElementById("delayed-mount");
      const status = document.getElementById("delayed-status");
      const slideBtn = document.getElementById("slide-btn");

      slideBtn.addEventListener("click", function () {
        status.textContent = "Animated button clicked";
      });

      window.setTimeout(function () {
        mount.textContent = "";
        const btn = document.createElement("button");
        btn.id = "delayed-btn";
        btn.type = "button";
        btn.textContent = "Continue After Delay";
        btn.addEventListener("click", function () {
          status.textContent = "Delayed button clicked";
        });
        mount.appendChild(btn);
      }, 300);
    })();
  </script>
</body>
</html>
"#;

/// Page with a modal overlay blocking an underlying button until dismissed.
pub const OVERLAY_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Modal Overlay — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    button { padding: 0.65rem 1rem; border: none; border-radius: 6px; font-weight: 600; cursor: pointer; }
    #target-btn { background: #2563eb; color: #ffffff; }
    #dismiss-overlay { background: #18181b; color: #ffffff; margin-top: 1rem; }
    #overlay-backdrop {
      position: fixed;
      inset: 0;
      background: rgba(24, 24, 27, 0.65);
      display: flex;
      align-items: center;
      justify-content: center;
      z-index: 1000;
    }
    #overlay-dialog {
      background: #ffffff;
      border-radius: 8px;
      padding: 1.5rem;
      max-width: 400px;
      width: 90%;
      box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.25);
    }
    #overlay-status { margin-top: 1rem; font-weight: 600; color: #065f46; }
  </style>
</head>
<body>
  <main>
    <h1>Modal Overlay Fixture</h1>
    <p>The primary action button below is blocked by a modal overlay until dismissed.</p>
    <button id="target-btn" type="button">Protected Action</button>
    <p id="overlay-status" role="status" aria-live="polite"></p>
  </main>

  <div id="overlay-backdrop" role="presentation">
    <div id="overlay-dialog" role="dialog" aria-modal="true" aria-labelledby="dialog-title">
      <h2 id="dialog-title">Cookie Notice</h2>
      <p>Dismiss this dialog to interact with the page behind it.</p>
      <button id="dismiss-overlay" type="button">Dismiss Overlay</button>
    </div>
  </div>

  <script>
    (function () {
      const backdrop = document.getElementById("overlay-backdrop");
      const dismissBtn = document.getElementById("dismiss-overlay");
      const targetBtn = document.getElementById("target-btn");
      const status = document.getElementById("overlay-status");

      dismissBtn.addEventListener("click", function () {
        backdrop.style.display = "none";
        status.textContent = "Overlay dismissed";
      });

      targetBtn.addEventListener("click", function () {
        status.textContent = "Protected action triggered";
      });
    })();
  </script>
</body>
</html>
"#;

/// Page with an open Shadow DOM host containing a labeled input and button.
pub const SHADOW_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Shadow DOM — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    #shadow-host { display: block; margin-top: 1rem; }
    #shadow-status { margin-top: 1rem; font-weight: 600; color: #065f46; }
  </style>
</head>
<body>
  <main>
    <h1>Open Shadow DOM Fixture</h1>
    <p>The labeled input and action button live inside an open shadow root.</p>
    <div id="shadow-host"></div>
    <p id="shadow-status" role="status" aria-live="polite"></p>
  </main>

  <script>
    (function () {
      const host = document.getElementById("shadow-host");
      const status = document.getElementById("shadow-status");
      const root = host.attachShadow({ mode: "open" });

      root.innerHTML = [
        "<style>",
        "  .box { border: 1px solid #d4d4d8; border-radius: 8px; padding: 1.25rem; display: grid; gap: 0.75rem; max-width: 360px; }",
        "  label { font-weight: 600; font-size: 0.9rem; }",
        "  input { padding: 0.55rem 0.7rem; border: 1px solid #a1a1aa; border-radius: 6px; }",
        "  button { padding: 0.6rem 1rem; border: none; border-radius: 6px; background: #2563eb; color: #fff; font-weight: 600; cursor: pointer; }",
        "</style>",
        '<div class="box">',
        '  <label for="shadow-name">Shadow Username</label>',
        '  <input id="shadow-name" type="text" placeholder="Enter username">',
        '  <button id="shadow-submit" type="button">Submit Shadow Form</button>',
        "</div>"
      ].join("\n");

      const input = root.getElementById("shadow-name");
      const button = root.getElementById("shadow-submit");

      button.addEventListener("click", function () {
        const value = input.value.trim() || "(empty)";
        status.textContent = "Shadow submitted: " + value;
      });
    })();
  </script>
</body>
</html>
"#;

/// Parent page embedding `/iframe-child`.
pub const IFRAME_PARENT_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Iframe Parent — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 780px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    iframe { width: 100%; height: 320px; border: 1px solid #d4d4d8; border-radius: 8px; }
  </style>
</head>
<body>
  <main>
    <h1>Iframe Parent Fixture</h1>
    <p>The embedded frame below loads <code>/iframe-child</code> with its own form.</p>
    <iframe id="child-frame" name="child-frame" title="Child Form Frame" src="/iframe-child"></iframe>
  </main>
</body>
</html>
"#;

/// Child iframe page with its own labeled form and submit handler.
pub const IFRAME_CHILD_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Iframe Child Form — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; margin: 1.25rem; color: #18181b; }
    form { display: grid; gap: 0.75rem; max-width: 380px; }
    label { font-weight: 600; font-size: 0.9rem; }
    input { padding: 0.55rem 0.7rem; border: 1px solid #d4d4d8; border-radius: 6px; }
    button { padding: 0.65rem 1rem; border: none; border-radius: 6px; background: #2563eb; color: #ffffff; font-weight: 600; cursor: pointer; }
    #iframe-status { margin-top: 0.75rem; font-weight: 600; color: #065f46; }
  </style>
</head>
<body>
  <main>
    <h2>Embedded Child Form</h2>
    <form id="iframe-form">
      <label for="iframe-email">Frame Email</label>
      <input id="iframe-email" name="iframe-email" type="email" placeholder="nested@example.com" required>
      <label for="iframe-note">Note</label>
      <input id="iframe-note" name="iframe-note" type="text" placeholder="Optional note">
      <button id="iframe-submit" type="submit">Save in Frame</button>
    </form>
    <p id="iframe-status" role="status" aria-live="polite"></p>
  </main>

  <script>
    (function () {
      const form = document.getElementById("iframe-form");
      const email = document.getElementById("iframe-email");
      const note = document.getElementById("iframe-note");
      const status = document.getElementById("iframe-status");

      form.addEventListener("submit", function (event) {
        event.preventDefault();
        status.textContent = "Saved: " + email.value.trim() + " (" + (note.value.trim() || "no note") + ")";
      });
    })();
  </script>
</body>
</html>
"#;

/// Single-page app fixture performing client-side route/view switches without reload.
pub const SPA_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>SPA — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 780px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    nav { display: flex; gap: 0.5rem; margin-bottom: 1.25rem; }
    nav button { padding: 0.55rem 0.95rem; border: 1px solid #d4d4d8; border-radius: 6px; background: #ffffff; cursor: pointer; font-weight: 600; }
    nav button[aria-current="page"] { background: #2563eb; border-color: #2563eb; color: #ffffff; }
    #view-container { border: 1px solid #e4e4e7; border-radius: 8px; padding: 1.25rem; min-height: 120px; }
  </style>
</head>
<body>
  <header>
    <h1>Single-Page App Fixture</h1>
    <nav aria-label="SPA Navigation">
      <button type="button" data-route="overview" aria-current="page">Overview</button>
      <button type="button" data-route="settings">Settings</button>
      <button type="button" data-route="activity">Activity</button>
    </nav>
  </header>

  <main id="view-container" aria-live="polite"></main>

  <script>
    (function () {
      const container = document.getElementById("view-container");
      const buttons = Array.from(document.querySelectorAll("nav button[data-route]"));

      const views = {
        overview: {
          title: "Overview",
          body: "Active workspace summary rendered client-side without full page reload."
        },
        settings: {
          title: "Settings",
          body: "Configure runtime timeouts, retry budgets, and snapshot preferences."
        },
        activity: {
          title: "Activity",
          body: "Recent trace executions: 3 succeeded, 0 failed."
        }
      };

      function render(route) {
        const key = Object.prototype.hasOwnProperty.call(views, route) ? route : "overview";
        const view = views[key];

        buttons.forEach(function (btn) {
          if (btn.getAttribute("data-route") === key) {
            btn.setAttribute("aria-current", "page");
          } else {
            btn.removeAttribute("aria-current");
          }
        });

        container.textContent = "";
        const heading = document.createElement("h2");
        heading.id = "spa-view-heading";
        heading.textContent = view.title;
        const paragraph = document.createElement("p");
        paragraph.textContent = view.body;
        container.appendChild(heading);
        container.appendChild(paragraph);
      }

      buttons.forEach(function (btn) {
        btn.addEventListener("click", function () {
          const route = btn.getAttribute("data-route") || "overview";
          window.history.pushState({ route: route }, "", "/spa#" + route);
          render(route);
        });
      });

      window.addEventListener("popstate", function () {
        const route = window.location.hash.replace(/^#/, "") || "overview";
        render(route);
      });

      const initial = window.location.hash.replace(/^#/, "") || "overview";
      render(initial);
    })();
  </script>
</body>
</html>
"#;

/// Render the cookie-auth login page, optionally displaying an error message.
pub fn login_html(error: Option<&str>) -> String {
    let error_block = error.map_or_else(String::new, |msg| {
        format!(
            r#"<p id="login-error" role="alert" style="color:#b91c1c;font-weight:600;">{msg}</p>"#
        )
    });

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Sign In — Vector Fixtures</title>
  <style>
    body {{ font-family: system-ui, -apple-system, sans-serif; max-width: 420px; margin: 3rem auto; padding: 0 1rem; color: #18181b; }}
    .card {{ border: 1px solid #e4e4e7; border-radius: 8px; padding: 1.5rem; }}
    form {{ display: grid; gap: 0.75rem; }}
    label {{ font-weight: 600; font-size: 0.9rem; }}
    input {{ padding: 0.6rem 0.75rem; border: 1px solid #d4d4d8; border-radius: 6px; }}
    button {{ margin-top: 0.5rem; padding: 0.7rem 1rem; border: none; border-radius: 6px; background: #2563eb; color: #ffffff; font-weight: 600; cursor: pointer; }}
    .hint {{ margin-top: 1rem; font-size: 0.85rem; color: #52525b; }}
  </style>
</head>
<body>
  <main class="card">
    <h1>Sign in</h1>
    {error_block}
    <form id="login-form" method="post" action="/auth/login">
      <label for="login-email">Email</label>
      <input id="login-email" name="email" type="email" autocomplete="username" placeholder="demo@vector.local" required>
      <label for="login-password">Password</label>
      <input id="login-password" name="password" type="password" autocomplete="current-password" placeholder="vector-demo" required>
      <button id="login-submit" type="submit">Sign In</button>
    </form>
    <p class="hint">Demo hint: any valid email address with a non-empty password signs in.</p>
  </main>
</body>
</html>
"#
    )
}

/// Authenticated dashboard page shown only when a valid session cookie is present.
pub const DASHBOARD_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Dashboard — Vector Fixtures</title>
  <style>
    body { font-family: system-ui, -apple-system, sans-serif; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: #18181b; }
    .card { border: 1px solid #e4e4e7; border-radius: 8px; padding: 1.5rem; }
    a { color: #2563eb; }
  </style>
</head>
<body>
  <main class="card">
    <h1>Authenticated Dashboard</h1>
    <p id="auth-status">You are signed in with an active fixture session cookie.</p>
    <p><a id="logout-link" href="/auth/logout">Sign out</a></p>
  </main>
</body>
</html>
"#;
