// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

"use strict";

const form = document.querySelector("#login-form");
const password = document.querySelector("#login-password");
const submit = document.querySelector("#login-submit");
const errorView = document.querySelector("#login-error");

const reveal = document.querySelector("#password-toggle");
function showPassword(visible) {
  password.type = visible ? "text" : "password";
  reveal.setAttribute("aria-label", visible ? "隐藏密码" : "显示密码");
  reveal.setAttribute("aria-pressed", String(visible));
}
reveal.addEventListener("click", () => showPassword(password.type === "password"));
window.addEventListener("pagehide", () => showPassword(false));

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (submit.disabled) return;
  showPassword(false);
  submit.disabled = true;
  submit.textContent = "登录中…";
  errorView.classList.add("hidden");
  try {
    const response = await fetch("/v1/auth/login", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ password: password.value }),
    });
    const payload = await response.json().catch(() => null);
    if (!response.ok) throw new Error(payload?.error?.message || "登录失败");
    password.value = "";
    window.location.replace(payload?.role === "admin" ? "/overview" : "/services");
  } catch (error) {
    errorView.textContent = error.message;
    errorView.classList.remove("hidden");
    password.select();
  } finally {
    submit.textContent = "登录";
    submit.disabled = false;
  }
});
