// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

/** Documentation only: building or copying these examples never sends a request. */
export function externalCallExamples(endpoint: string): Record<string, string> {
  const base = endpoint.replace(/\/+$/, '');
  const headers = [
    "  -H 'Authorization: Bearer <APP_KEY>'",
    "  -H 'X-Exoharness-Client-Id: <APP_ID>'",
    "  -H 'X-Exoharness-User-Id: <USER_ID>'",
  ];
  const continuation = ' ' + String.fromCharCode(92) + '\n';
  const message = JSON.stringify({prompt: '你好，介绍一下你自己', stream: true, attachments: []});
  const direct = [
    `curl --fail-with-body -sS -N -X POST '${base}/chat'`,
    ...headers,
    "  -H 'Idempotency-Key: <MESSAGE_ID>'",
    "  -H 'Content-Type: application/json'",
    "  -H 'Accept: text/event-stream'",
  ];
  return {
    task: [
      `curl --fail-with-body -sS -X POST '${base}/runs'`,
      ...headers,
      "  -H 'Idempotency-Key: <TASK_ID>'",
      "  -H 'Content-Type: application/json'",
      `  --data-raw '${JSON.stringify({workflow: 'skill:<SKILL_NAME>', input: {}})}'`,
    ].join(continuation),
    tasks: [
      `curl --fail-with-body -sS '${base}/runs?active=true'`,
      ...headers,
    ].join(continuation),
    chat: [...direct, `  --data-raw '${message}'`].join(continuation),
    resume: [...direct, "  -H 'Last-Event-ID: <LAST_EVENT_ID>'", `  --data-raw '${message}'`].join(continuation),
    create: [
      `curl --fail-with-body -sS -X POST '${base}/sessions'`,
      ...headers,
      "  -H 'Idempotency-Key: conversation-default'",
      "  -H 'Content-Type: application/json'",
      `  --data-raw '${JSON.stringify({title: '用户对话'})}'`,
    ].join(continuation),
    message: [
      `curl --fail-with-body -sS -X POST '${base}/sessions/<SESSION_ID>/turns'`,
      ...headers,
      "  -H 'Content-Type: application/json'",
      `  --data-raw '${JSON.stringify({prompt: '你好，介绍一下你自己', attachments: []})}'`,
    ].join(continuation),
    events: [
      `curl --fail-with-body -sS -N '${base}/runs/<RUN_ID>/events'`,
      ...headers,
      "  -H 'Accept: text/event-stream'",
    ].join(continuation),
    history: [
      `curl --fail-with-body -sS '${base}/sessions/<SESSION_ID>?turn_limit=8'`,
      ...headers,
    ].join(continuation),
  };
}
