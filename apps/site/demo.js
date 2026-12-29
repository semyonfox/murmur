"use strict";

// these are fictional pairs, not output from a speech or cleanup model
/** @typedef {Pick<import("../desktop/src/bindings").HistoryEntry, "transcription_text" | "post_processed_text"> & {name: string, icon: string}} Sample */
/** @type {Sample[]} */
const samples = [
    {
        name: "Sample message",
        icon: "bubble",
        transcription_text: "Um, can we meet by the lighthouse on Thursday, sorry, Friday at six?",
        post_processed_text: "Can we meet by the lighthouse on Friday at six?",
    },
    {
        name: "Sample note",
        icon: "note",
        transcription_text: "bring the blue notebook and uh a spare pencil for the sketch walk",
        post_processed_text: "Bring the blue notebook and a spare pencil for the sketch walk.",
    },
    {
        name: "Sample email",
        icon: "mail",
        transcription_text: "hi Jo thanks for the map could you send the ferry times too",
        post_processed_text: "Hi Jo,\nThanks for the map. Could you send the ferry times too?",
    },
];

const theme = document.querySelector("#theme");
const systemTheme = matchMedia("(prefers-color-scheme: dark)");
function setTheme(dark) {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    theme.setAttribute("aria-pressed", String(dark));
}
setTheme(systemTheme.matches);
systemTheme.addEventListener("change", (event) => setTheme(event.matches));
theme.addEventListener("click", () => setTheme(theme.getAttribute("aria-pressed") !== "true"));
theme.hidden = false;

const transcript = document.querySelector("#transcript");
const versions = document.querySelector(".versions");
const copy = document.querySelector("#copy-sample");
const feedback = document.querySelector("#feedback");
const field = document.querySelector("#query");
const clear = document.querySelector("#clear");
const results = document.querySelector("#results");
const result = document.querySelector("#result");
const matches = document.querySelector("#matches");
let selected = 0;

// a static illustration of the sample's phrasing, never a recording level
const wave = document.querySelector("#wave");
function drawWave(index) {
    const groups = [
        [5, 10, 4, 17, 25, 14, 3, 5, 12, 21, 28, 17, 7, 3, 19, 10, 14, 5, 11, 17, 4],
        [4, 14, 20, 10, 3, 13, 27, 16, 8, 24, 17, 6, 9, 21, 16, 3, 7, 12, 20, 10, 3],
        [6, 11, 19, 4, 2, 8, 18, 11, 5, 16, 21, 9, 6, 17, 27, 17, 3, 9, 18, 7, 4],
    ][index];
    wave.replaceChildren();
    for (let i = 0; i < 84; i++) {
        const height = groups[Math.floor(i / 4)] * [0.53, 0.9, 0.68, 1][i % 4];
        const bar = document.createElementNS("http://www.w3.org/2000/svg", "path");
        bar.setAttribute("d", `M${2.5 + 5 * i} ${30 - height}v${2 * height}`);
        wave.append(bar);
    }
}

function showSample(index, raw) {
    const sample = samples[index];
    selected = index;
    document.querySelector("#kind").setAttribute("href", "#" + sample.icon);
    document.querySelector("#sample-name").textContent = sample.name;
    document.querySelector("#position").textContent = `${index + 1} / ${samples.length}`;
    const version = raw ? "raw" : "cleaned";
    document.querySelector(`input[value="${version}"]`).checked = true;
    transcript.textContent = raw ? sample.transcription_text : sample.post_processed_text ?? sample.transcription_text;
    feedback.textContent = "";
    copy.querySelector("use").setAttribute("href", "#copy");
    copy.querySelector("span").textContent = "Copy";
    drawWave(index);
}
function changeSample(offset) {
    showSample((selected + offset + samples.length) % samples.length, true);
}
document.querySelector("#next").addEventListener("click", () => changeSample(1));
document.querySelector("#previous").addEventListener("click", () => changeSample(-1));
versions.addEventListener("change", () => {
    showSample(selected, document.querySelector('input[value="raw"]').checked);
});

copy.addEventListener("click", async () => {
    const text = transcript.textContent;
    copy.disabled = true;
    try {
        await navigator.clipboard.writeText(text);
        if (text !== transcript.textContent) return;
        copy.querySelector("use").setAttribute("href", "#tick");
        copy.querySelector("span").textContent = "Copied";
        feedback.textContent = "Displayed text copied.";
    } catch {
        if (text !== transcript.textContent) return;
        window.getSelection()?.selectAllChildren(transcript);
        feedback.textContent = "Clipboard unavailable. Copy the selected text manually.";
    } finally {
        copy.disabled = false;
    }
});

function search() {
    const query = field.value.trim().replace(/\s+/g, " ").toLowerCase();
    clear.hidden = !field.value;
    results.replaceChildren();
    samples.forEach((entry, index) => {
        const cleaned = entry.post_processed_text;
        const raw = !cleaned || !cleaned.toLowerCase().replace(/\s+/g, " ").includes(query);
        const text = raw ? entry.transcription_text : cleaned;
        const line = text.replace(/\s+/g, " ");
        const start = line.toLowerCase().indexOf(query);
        if (start === -1) return;
        const row = result.content.cloneNode(true);
        const excerpt = row.querySelector(".excerpt");
        row.querySelector(".result-label").textContent = entry.name + (raw ? " (original)" : " (cleaned up)");
        if (query) {
            const mark = document.createElement("mark");
            mark.textContent = line.slice(start, start + query.length);
            excerpt.append(line.slice(0, start), mark, line.slice(start + query.length));
        } else {
            excerpt.textContent = line;
        }
        row.querySelector("button").addEventListener("click", () => {
            showSample(index, raw);
            versions.querySelector(":checked").focus({preventScroll: true});
            document.querySelector("#demo").scrollIntoView({block: "center"});
        });
        results.append(row);
    });
    const count = results.childElementCount;
    matches.textContent = count
        ? `${count} sample${count === 1 ? "" : "s"}. Choose one to compare or copy.`
        : "No matching samples. Try a shorter phrase or clear your search.";
}
function find(phrase) {
    field.value = phrase;
    search();
    field.focus();
}
field.addEventListener("input", search);
field.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.isComposing) find("");
});
clear.addEventListener("click", () => find(""));
document.querySelector("#example").addEventListener("click", () => find("Thursday"));

function revealPrivacy() {
    if (location.hash === "#privacy") document.querySelector("#privacy").open = true;
}
document.querySelector('a[href="#privacy"]').addEventListener("click", () => {
    document.querySelector("#privacy").open = true;
});
revealPrivacy();
showSample(0, true);
search();
for (const el of document.querySelectorAll(".controls, .pager, #example, .history-demo")) el.hidden = false;
