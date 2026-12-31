import { expect, test, type Page } from "@playwright/test";
import { installFixture, sampleHistory, sampleModel } from "./fixtures";

test.use({ permissions: ["clipboard-read", "clipboard-write"] });

async function commandsCalled(page: Page, command: string) {
  return page.evaluate((name) => {
    return window.__murmurTestCalls
      .filter((call) => call.command === name)
      .map((call) => call.args);
  }, command);
}

async function openHistory(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "History", exact: true }).click();
}

test("fresh local setup directs users to Models without a download", async ({
  page,
}, testInfo) => {
  await installFixture(page, {
    settings: {
      onboarding_completed: false,
      bindings: {
        transcribe: {
          id: "transcribe",
          name: "Dictation shortcut",
          description: "",
          default_binding: "ctrl+space",
          current_binding: "ctrl+space",
        },
      },
    },
  });
  await page.goto("/");
  await expect(
    page.getByRole("button", { name: "Use a speech endpoint" }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Use a speech endpoint" }).click();
  await expect(
    page.getByRole("heading", { name: "Models", exact: true }),
  ).toBeVisible();
  expect(await commandsCalled(page, "download_model")).toEqual([]);
  await page.screenshot({ path: testInfo.outputPath("first-use-models.png") });
});

test("ready dictation explains the saved hold activation", async ({
  page,
}, testInfo) => {
  await installFixture(page, {
    models: [sampleModel],
    settings: {
      selected_model: sampleModel.id,
      shortcut_activation: "push_to_talk",
      bindings: {
        transcribe: {
          id: "transcribe",
          name: "Dictation shortcut",
          description: "",
          default_binding: "ctrl+space",
          current_binding: "ctrl+space",
        },
      },
    },
  });
  await page.goto("/");
  await expect(
    page.getByText("Hold Ctrl + Space to dictate, then release to finish"),
  ).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("desktop-dictation.png") });
});

test("browsing a catalog card does not download until its named action", async ({
  page,
}) => {
  await installFixture(page, {
    models: [
      {
        ...sampleModel,
        is_downloaded: false,
        source: {
          HuggingFace: { repo_id: "fixture/catalog", revision: "synthetic" },
        },
      },
    ],
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Models", exact: true }).click();
  await page
    .getByRole("button", { name: "Browse 1 models to download" })
    .click();
  await page
    .getByRole("heading", { name: "Whisper Tiny", exact: true })
    .click();
  expect(await commandsCalled(page, "download_model")).toEqual([]);
  await page
    .getByRole("button", { name: "Download Whisper Tiny", exact: true })
    .click();
  await expect
    .poll(() => commandsCalled(page, "download_model"))
    .toHaveLength(1);
});

test("remote Ollama is described as sending text in Dictation and Privacy", async ({
  page,
}) => {
  await installFixture(page, {
    settings: {
      post_process_enabled: true,
      post_process_provider_id: "ollama",
      post_process_providers: [
        {
          id: "ollama",
          label: "Ollama",
          base_url: "https://cleanup.example.invalid/v1",
        },
      ],
    },
  });
  await page.goto("/");
  await expect(page.getByText(/Transcript text is sent to/)).toBeVisible();
  await expect(page.getByText(/cleanup runs locally/)).toHaveCount(0);
  await page.getByRole("button", { name: "Privacy", exact: true }).click();
  await expect(
    page.getByText(/Transcript text and your dictionary words are sent to/),
  ).toBeVisible();
  await expect(page.getByText(/Cleaned up on this computer/)).toHaveCount(0);
});

test("history displays and copies each transcript form", async ({
  page,
}, testInfo) => {
  await installFixture(page, { history: [sampleHistory] });
  await openHistory(page);
  await expect(
    page.getByText(sampleHistory.post_processed_text!, { exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Copy transcription to clipboard" })
    .click();
  await expect
    .poll(() => page.evaluate(() => navigator.clipboard.readText()))
    .toBe(sampleHistory.post_processed_text);
  await page.getByRole("button", { name: "Show raw text" }).click();
  await expect(
    page.getByText(sampleHistory.transcription_text, { exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Copy transcription to clipboard" })
    .click();
  await expect
    .poll(() => page.evaluate(() => navigator.clipboard.readText()))
    .toBe(sampleHistory.transcription_text);
  await page.screenshot({
    path: testInfo.outputPath("history-raw-recovery.png"),
  });
});

test("history can recover a raw phrase on an older page", async ({ page }) => {
  const history = Array.from({ length: 31 }, (_, index) => ({
    ...sampleHistory,
    id: 31 - index,
  }));
  const older = history[30];
  older.transcription_text = "meet on Thursday sorry Friday at six";
  older.post_processed_text = "Meet on Friday at six.";
  await installFixture(page, { history });
  await openHistory(page);

  const search = page.getByRole("searchbox");
  await search.fill(" THURSDAY ");
  await expect(page.getByText(/Try a shorter phrase/)).toBeVisible();
  await page.getByRole("button", { name: "Search older entries" }).click();
  await expect(page.getByText(older.transcription_text)).toBeVisible();
  await page
    .getByRole("button", { name: "Copy transcription to clipboard" })
    .click();
  await expect(page.getByText("Copied displayed transcript.")).toBeAttached();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    older.transcription_text,
  );

  await search.fill("six.");
  await expect(page.getByText(older.post_processed_text)).toBeVisible();
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(page.getByText(sampleHistory.post_processed_text!)).toHaveCount(
    30,
  );
});

test("history cancellation retains the entry and never invokes deletion", async ({
  page,
}) => {
  await installFixture(page, { history: [sampleHistory] });
  await openHistory(page);
  await page.getByRole("button", { name: "Delete entry" }).click();
  await expect
    .poll(() => commandsCalled(page, "plugin:dialog|message"))
    .toHaveLength(1);
  expect(
    (await commandsCalled(page, "plugin:dialog|message"))[0],
  ).toMatchObject({
    buttons: { OkCancelCustom: ["Delete", "Cancel"] },
  });
  expect(await commandsCalled(page, "delete_history_entry")).toEqual([]);
  await expect(
    page.getByText(sampleHistory.post_processed_text!, { exact: true }),
  ).toBeVisible();
});

test("confirmed deletion removes the entry after success", async ({ page }) => {
  await installFixture(page, { history: [sampleHistory], confirmDelete: true });
  await openHistory(page);
  await page.getByRole("button", { name: "Delete entry" }).click();
  await expect
    .poll(() => commandsCalled(page, "delete_history_entry"))
    .toEqual([{ id: 1 }]);
  await expect(page.getByText("No transcriptions yet")).toBeVisible();
});

test("failed deletion preserves recovery text and reports the error", async ({
  page,
}) => {
  await installFixture(page, {
    history: [sampleHistory],
    confirmDelete: true,
    deleteFailure: true,
  });
  await openHistory(page);
  await page.getByRole("button", { name: "Delete entry" }).click();
  await expect(page.getByRole("alert")).toContainText(
    "Couldn't delete this dictation. It's still saved. Try again.",
  );
  await expect(
    page.getByText(sampleHistory.post_processed_text!, { exact: true }),
  ).toBeVisible();
});

for (const failure of ["returned", "thrown"] as const) {
  test(`history ${failure} failure offers retry instead of an empty state`, async ({
    page,
  }, testInfo) => {
    await installFixture(page, { historyFailure: failure });
    await openHistory(page);
    await expect(page.getByRole("alert")).toContainText(
      "Your history did not load",
    );
    await expect(page.getByText("No transcriptions yet")).toHaveCount(0);
    await page.getByRole("button", { name: "Retry loading" }).click();
    await expect
      .poll(() => commandsCalled(page, "get_history_entries"))
      .toHaveLength(2);
    await page.screenshot({ path: testInfo.outputPath("history-error.png") });
  });
}

test("a setting that fails to save goes back and says so", async ({ page }) => {
  await installFixture(page, { settingFailure: true });
  await page.goto("/");
  const sounds = page.getByRole("checkbox", { name: "Start and stop sounds" });
  await sounds.press("Space");
  await expect(
    page.getByText("That setting was not saved, so your old choice is back"),
  ).toBeVisible();
  await expect(page.getByText("Synthetic setting error")).toBeVisible();
  await expect(sounds).not.toBeChecked();
});

test("loading is announced before the successful empty state", async ({
  page,
}) => {
  await installFixture(page, { historyDelayMs: 500 });
  await openHistory(page);
  await expect(page.getByRole("status")).toContainText("Loading");
  await expect(page.getByText("No transcriptions yet")).toBeVisible();
});

test("named switches and retention keyboard dismissal preserve focus", async ({
  page,
}) => {
  await page.setViewportSize({ width: 680, height: 570 });
  await installFixture(page, { history: [sampleHistory] });
  await page.goto("/");
  await expect(
    page.getByRole("checkbox", { name: "Start and stop sounds" }),
  ).toBeAttached();
  await page.getByRole("button", { name: "History", exact: true }).click();
  const retention = page.getByRole("button", {
    name: "Keep recordings and transcripts: Forever",
  });
  await retention.scrollIntoViewIfNeeded();
  await retention.focus();
  await page.keyboard.press("Enter");
  await expect(retention).toHaveAttribute("aria-expanded", "true");
  await expect(
    page.getByRole("button", { name: "3 months", exact: true }),
  ).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Escape");
  await expect(retention).toBeFocused();
  await expect(retention).toHaveAttribute("aria-expanded", "false");
  await expect(
    page.getByRole("button", { name: "Forever", exact: true }),
  ).toHaveCount(0);
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(retention).toBeFocused();
});

test("moving between help buttons skips the first hover delay", async ({
  page,
}) => {
  await installFixture(page);
  await page.goto("/");
  const help = page.getByRole("button", { name: /^More information:/ });
  const first = help.first();
  const second = help.nth(1);

  await first.hover();
  await expect(first).toHaveAttribute("aria-expanded", "false", {
    timeout: 100,
  });
  await expect(first).toHaveAttribute("aria-expanded", "true");

  await second.hover();
  await expect(second).toHaveAttribute("aria-expanded", "true", {
    timeout: 250,
  });
  await expect(page.getByRole("tooltip")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("tooltip")).toHaveCount(0);
});

test("returning to Lectures shows the native recording start time", async ({
  page,
}) => {
  const startedAt = 1791021600000;
  await installFixture(page, {
    lectureStatus: { state: "recording", started_at: startedAt },
  });
  await page.goto("/");
  const lectures = page.getByRole("button", { name: "Lectures", exact: true });
  await lectures.click();
  const time = await page.evaluate(
    (start) => new Date(start).toLocaleTimeString(),
    startedAt,
  );
  const status = page.getByText(`Recording since ${time}`, { exact: true });
  await expect(status).toBeVisible();
  await page.getByRole("button", { name: "History", exact: true }).click();
  await lectures.click();
  await expect(status).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Choose audio file" }),
  ).toBeDisabled();
});

test("returning to Lectures shows a running import", async ({ page }) => {
  await installFixture(page, {
    lectureStatus: { state: "working", progress: { completed: 1, total: 3 } },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Lectures", exact: true }).click();
  const choose = page.getByRole("button", { name: "Choose audio file" });
  await expect(page.getByText("Transcribing 1 of 3 parts")).toBeVisible();
  await expect(choose).toBeDisabled();
  await page.evaluate(() =>
    window.__murmurEmitEvent("lecture-status", { state: "idle" }),
  );
  await expect(choose).toBeEnabled();
});

test("count-based history retention names its numeric limit", async ({
  page,
}) => {
  await installFixture(page, {
    settings: {
      recording_retention_period: "preserve_limit",
      history_limit: 1000,
    },
  });
  await openHistory(page);
  const limit = page.getByRole("spinbutton", { name: "Recordings to keep" });
  await expect(limit).toHaveValue("1000");
  await limit.fill("");
  await limit.press("Tab");
  await expect(limit).toHaveValue("1000");
  expect(await commandsCalled(page, "update_history_limit")).toEqual([]);
  await limit.fill("5");
  await limit.press("Tab");
  await expect
    .poll(() => commandsCalled(page, "plugin:dialog|message"))
    .toEqual([
      expect.objectContaining({ message: expect.stringContaining("5") }),
    ]);
});

test("permission polling failure restores an actionable request button", async ({
  page,
}) => {
  await installFixture(page, {
    settings: { onboarding_completed: false },
    platform: "windows",
    permissionPollingFailure: true,
  });
  await page.goto("/");
  const request = page.getByRole("button", {
    name: /Open.*Settings|Grant.*Microphone/i,
  });
  await request.click();
  await expect(
    page.getByText(/Enable microphone access in system settings/),
  ).toBeVisible();
  await expect(
    page.getByText(/Enable microphone access in system settings/),
  ).toHaveCount(0, { timeout: 6000 });
  await expect(request).toBeVisible({ timeout: 6000 });
  await request.click();
  await expect
    .poll(() => commandsCalled(page, "open_microphone_privacy_settings"))
    .toHaveLength(2);
});

test("denied permission keeps system settings reachable while polling", async ({
  page,
}, testInfo) => {
  await installFixture(page, {
    settings: { onboarding_completed: false },
    platform: "windows",
  });
  await page.goto("/");
  const settingsButton = page.getByRole("button", { name: /Open.*settings/i });
  await settingsButton.click();
  await expect(
    page.getByText(/Enable microphone access in system settings/),
  ).toBeVisible();
  await expect
    .poll(
      async () =>
        (await commandsCalled(page, "get_windows_microphone_permission_status"))
          .length,
    )
    .toBeGreaterThanOrEqual(3);
  await expect(settingsButton).toBeVisible();
  await settingsButton.click();
  await expect
    .poll(() => commandsCalled(page, "open_microphone_privacy_settings"))
    .toHaveLength(2);
  await page.screenshot({
    path: testInfo.outputPath("permission-recovery.png"),
  });
});

test("narrow controls fit and every navigation destination stays reachable", async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await installFixture(page, { history: [sampleHistory] });
  await page.goto("/");
  const overflowing = await page
    .locator("button")
    .evaluateAll((buttons) =>
      buttons
        .filter(
          (button) =>
            !button.closest("nav") &&
            button.getBoundingClientRect().right > innerWidth + 1,
        )
        .map((button) => button.textContent),
    );
  expect(overflowing).toEqual([]);
  await page.screenshot({ path: testInfo.outputPath("narrow-dictation.png") });
  await page.getByRole("button", { name: "About", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "About", exact: true, level: 1 }),
  ).toBeVisible();
  await page.getByRole("button", { name: "History", exact: true }).click();
  await expect(
    page.getByText(sampleHistory.post_processed_text!, { exact: true }),
  ).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("narrow-history.png") });
});

test("a suggested word is only saved after choosing Add", async ({
  page,
}, testInfo) => {
  await installFixture(page, { suggestions: ["Niamh", "PostgreSQL"] });
  await page.goto("/");
  await page.getByRole("button", { name: "Dictionary", exact: true }).click();
  await expect(page.getByText("Suggested words")).toBeVisible();
  expect(await commandsCalled(page, "update_custom_words")).toEqual([]);
  await page.screenshot({ path: testInfo.outputPath("suggestions.png") });
  await page.getByRole("button", { name: "Add Niamh" }).click();
  await expect
    .poll(() => commandsCalled(page, "update_custom_words"))
    .toEqual([{ words: ["Niamh"] }]);
  await expect(page.getByRole("button", { name: "Add Niamh" })).toHaveCount(0);
});

test("a snippet can be added, changed and deleted", async ({ page }) => {
  await installFixture(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Dictionary", exact: true }).click();
  await page.getByLabel("When I say").fill("my email");
  await page.getByLabel("Insert this text").fill("niamh@example.com");
  await page.getByRole("button", { name: "Add snippet" }).click();
  await page.getByRole("button", { name: "Edit my email" }).click();
  await page.getByLabel("Insert this text").fill("niamh@example.org");
  await page.getByRole("button", { name: "Save snippet" }).click();
  await expect(page.getByText("niamh@example.org")).toBeVisible();
  await expect(page.getByText("niamh@example.com")).toHaveCount(0);
  await page.getByRole("button", { name: "Delete my email" }).click();
  await expect(page.getByText("niamh@example.org")).toHaveCount(0);
});

test("an open app can be given its own tone", async ({ page }) => {
  await installFixture(page, { openApps: ["discord", "kitty"] });
  await page.goto("/");
  await page.getByRole("button", { name: "Cleanup", exact: true }).click();
  await page.getByRole("button", { name: /^Add an open app/ }).click();
  await page.getByRole("button", { name: "discord", exact: true }).click();
  await page.getByRole("button", { name: /^Tone in discord/ }).click();
  await page
    .getByRole("button", { name: "Very casual", exact: true })
    .first()
    .click();
  await expect
    .poll(() => commandsCalled(page, "update_app_modes"))
    .toEqual([
      { modes: [{ app: "discord", formality: null }] },
      { modes: [{ app: "discord", formality: 1 }] },
    ]);
  const nearby = page.getByRole("checkbox", {
    name: /^Use text near the cursor/,
  });
  await expect(nearby).not.toBeChecked();
  await nearby.check();
  await page.getByRole("button", { name: "Try it in discord" }).click();
  await expect(page.getByText("Hi Niamh, the regatta")).toBeVisible();
  await page.getByRole("button", { name: "Remove discord" }).click();
  await expect(
    page.getByRole("button", { name: /^Tone in discord/ }),
  ).toHaveCount(0);
});

test("an update is only installed when asked, and a refusal is explained", async ({
  page,
}) => {
  await installFixture(page, { newVersion: "0.2.0" });
  await page.goto("/");
  await page.getByRole("button", { name: "About", exact: true }).click();
  await page.getByRole("button", { name: "Check for updates" }).click();
  await expect(page.getByText("Version 0.2.0 is available.")).toBeVisible();
  expect(await commandsCalled(page, "install_update")).toEqual([]);
  await page.getByRole("button", { name: "Install and restart" }).click();
  await expect(
    page.getByText(/couldn't be confirmed as a real Murmur release/),
  ).toBeVisible();
});
