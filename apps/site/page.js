const root = document.documentElement;
const still = matchMedia("(prefers-reduced-motion: reduce)");
const moves = !still.matches && "animate" in root && "IntersectionObserver" in window;
if (moves) root.classList.add("threading");

const running = new Set();
let settled = false;

function play(element, frames, length, options = {}) {
    const animation = element.animate(
        frames.map(([at, frame]) => ({ ...frame, offset: at / length })),
        { duration: length, fill: "backwards", ...options },
    );
    running.add(animation);
    animation.finished.then(() => running.delete(animation), () => running.delete(animation));
    return animation;
}

function finishAll() {
    settled = true;
    for (const animation of [...running]) animation.cancel();
    running.clear();
    root.classList.remove("cutting", "threading");
}

function fall(start, from, angle) {
    const drop = Math.min(560, Math.max(260, Math.sqrt(-from.y / 1700) * 1000));
    const bounce = Math.min(9, -from.y * 0.05);
    const frames = [
        [start, { translate: `${from.x}px ${from.y}px`, rotate: "0deg", easing: "ease-in" }],
        [start + 130, { translate: `${from.x}px ${from.y + 5}px`, rotate: `${angle * 0.3}deg` }],
    ];
    for (let step = 1; step <= 12; step += 1) {
        const t = step / 12;
        const y = (from.y + 5) * (1 - t * t);
        frames.push([
            start + 130 + drop * t,
            { translate: `${from.x * (1 - t)}px ${y}px`, rotate: `${angle * (0.3 + 1.05 * t ** 1.4)}deg` },
        ]);
    }
    for (let step = 1; step <= 6; step += 1) {
        const t = step / 6;
        frames.push([
            start + 130 + drop + 170 * t,
            { translate: `0px ${-bounce * 4 * t * (1 - t)}px`, rotate: `${angle * (1.35 - 0.35 * t)}deg` },
        ]);
    }
    return frames;
}

const angleOf = (element) => parseFloat(getComputedStyle(element).rotate) || 0;

function coloursOf(piece) {
    const { backgroundColor, color, borderColor, boxShadow } = getComputedStyle(piece);
    return { backgroundColor, color, borderColor, boxShadow };
}

function dye(piece, colours, start, length) {
    const paint = (element, tape, cut) => {
        const done = Math.min(start + 140, length - 1);
        return play(element, [[0, tape], [start, tape], [done, cut], [length, cut]], length);
    };
    return [
        paint(
            piece,
            { backgroundColor: "#10211e", color: "#f6fcf9", borderColor: "#2c4a43", boxShadow: "0 0 0 #0000" },
            colours,
        ),
        ...[...piece.querySelectorAll("svg")].map((wave) => paint(wave, { color: "#8ce8c5" }, { color: colours.color })),
    ];
}

function cutHero() {
    const bench = document.querySelector(".bench");
    const tape = bench.querySelector(".tape");
    const join = tape.querySelector(".join");
    const blade = bench.querySelector(".blade");
    const [um, wrong] = bench.querySelectorAll(".cut");
    const parts = [...tape.children];
    const left = parts.slice(0, parts.indexOf(join));
    const right = parts.slice(parts.indexOf(join) + 1);
    const box = tape.getBoundingClientRect();
    const em = parseFloat(getComputedStyle(bench).fontSize);
    const seam = right[0].getBoundingClientRect().left;
    const first = left[1].getBoundingClientRect().left;
    const wide = wrong.offsetWidth;
    const start = Math.min(Math.max(seam - (wide - um.offsetWidth) / 2, 4), Math.max(4, innerWidth - wide - 8));
    const away = seam - start;
    const apart = wide - away - 1;
    const length = 2300;
    const slip = Math.max(2, em * 0.09);
    const up = (piece) => tape.offsetTop - piece.offsetTop;
    const close = { easing: "cubic-bezier(.65, 0, .3, 1)" };
    const angle = angleOf(wrong);

    const slide = (from, shut, base = 0, y = 0) => {
        const at = (px) => ({ translate: `${base + px}px ${y}px` });
        const sign = Math.sign(from) || -1;
        return [
            [0, at(from)],
            [sign < 0 ? 760 : 1120, at(from)],
            [sign < 0 ? 830 : 1190, at(from + sign * slip)],
            [1480, { ...at(from + sign * slip), ...close }],
            [shut, at(-sign * 1.5)],
            [shut + 90, at(0)],
            [length, at(0)],
        ];
    };
    for (const part of left) play(part, slide(-away, 1840), length);
    for (const part of right) play(part, slide(apart, 1840), length);

    const inTape = { x: start - wrong.offsetLeft, y: up(wrong) };
    const drop = fall(1190, inTape, angle);
    play(wrong, [[0, drop[0][1]], ...drop, [length, { translate: "0px 0px", rotate: `${angle}deg` }]], length);
    dye(wrong, coloursOf(wrong), 260, length);

    play(join, [
        [0, { opacity: 0, translate: "0px -1.6em", scale: "1.3" }],
        [1860, { opacity: 0, translate: "0px -1.6em", scale: "1.3", easing: "ease-in" }],
        [2040, { opacity: 1, translate: "0px 0px", scale: "1" }],
        [length, { opacity: 1, translate: "0px 0px", scale: "1" }],
    ], length);

    root.classList.add("cutting");
    const tall = blade.getBoundingClientRect().height;
    const through = box.height - tall * 0.42;
    const edge = start - bench.getBoundingClientRect().left;
    const spot = (px, y, opacity, easing = "linear") => ({ translate: `${px}px ${y}px`, rotate: "4deg", opacity, easing });
    const visit = play(blade, [
        [0, spot(edge, -tall * 1.3, 0)],
        [440, spot(edge, -tall * 1.3, 0, "ease-out")],
        [560, spot(edge, -tall, 1, "cubic-bezier(.6, 0, .9, .6)")],
        [780, spot(edge, through, 1, "ease-in-out")],
        [960, spot(edge + wide, through, 1, "cubic-bezier(.6, 0, .9, .6)")],
        [1140, spot(edge + wide, -tall, 1, "ease-out")],
        [1260, spot(edge + wide, -tall * 1.3, 0)],
        [length, spot(edge + wide, -tall * 1.3, 0)],
    ], length);
    visit.finished.then(() => root.classList.remove("cutting"), () => {});

    const fits = first - um.offsetWidth > -2;
    const spare = { x: fits ? first - um.offsetWidth - um.offsetLeft + 1 : 0, y: up(um) };
    const tucked = fits ? {} : { scale: "0.9" };
    um.style.zIndex = fits ? "" : "0";
    const umColours = coloursOf(um);
    const held = [
        play(um, slide(fits ? -away : 0, 1840, spare.x, spare.y).map(([at, frame]) => [at, { ...frame, ...tucked, rotate: "0deg" }]), length, { fill: "both" }),
        ...dye(um, umColours, 1, 1000),
    ];
    held.slice(1).forEach((animation) => animation.pause());

    let loose = false;
    const discard = async () => {
        if (loose || settled || scrollY < 12) return;
        loose = true;
        removeEventListener("scroll", discard);
        await visit.finished.catch(() => {});
        if (settled) return;
        const path = fall(170, spare, angleOf(um) || -11);
        const total = path.at(-1)[0];
        const landing = [play(um, [[0, path[0][1]], ...path], total, { fill: "both" }), ...dye(um, umColours, 0, total)];
        held.forEach((animation) => animation.cancel());
        await landing[0].finished.catch(() => {});
        landing[0].cancel();
        um.style.zIndex = "";
    };
    addEventListener("scroll", discard, { passive: true });
}

function cutTake(said) {
    const piece = said.querySelector("del");
    const rest = said.querySelector(".rest");
    const wide = piece.offsetWidth;
    const from = { x: rest.offsetLeft - piece.offsetLeft - 4, y: rest.offsetTop + rest.offsetHeight / 2 - piece.offsetTop - piece.offsetHeight / 2 };
    const path = fall(260, from, angleOf(piece));
    const total = Math.max(path.at(-1)[0], 1000);
    const animations = [
        play(piece, [[0, path[0][1]], ...path, [total, {}]].filter(([at], i, all) => i === 0 || at > all[i - 1][0] || i === 1), total),
        play(rest, [
            [0, { translate: `${wide}px 0px` }],
            [130, { translate: `${wide}px 0px` }],
            [200, { translate: `${wide + 4}px 0px` }],
            [520, { translate: `${wide + 4}px 0px`, easing: "cubic-bezier(.65, 0, .3, 1)" }],
            [850, { translate: "-1.5px 0px" }],
            [930, { translate: "0px 0px" }],
            [total, { translate: "0px 0px" }],
        ], total),
        play(rest, [[0, { opacity: 0 }], [total - 90, { opacity: 0 }], [total, { opacity: 1 }]], total, { pseudoElement: "::before" }),
    ];
    animations.forEach((animation) => animation.pause());
    const eye = new IntersectionObserver(
        ([entry]) => {
            if (!entry.isIntersecting) return;
            eye.disconnect();
            if (!settled) animations.forEach((animation) => animation.play());
        },
        { rootMargin: "0px 0px -28% 0px", threshold: 0.6 },
    );
    eye.observe(said);
}

addEventListener("DOMContentLoaded", async () => {
    const status = document.querySelector("[role=status]");
    for (const button of document.querySelectorAll("[data-copy]")) {
        button.hidden = !navigator.clipboard;
        button.addEventListener("click", async () => {
            await navigator.clipboard.writeText(document.getElementById(button.dataset.copy).textContent);
            button.firstChild.data = "Copied";
            status.textContent = "Copied";
            setTimeout(() => {
                button.firstChild.data = "Copy";
                status.textContent = "";
            }, 2000);
        });
    }
    if (!moves) return;
    try {
        await Promise.race([document.fonts.load("700 1em Figtree"), new Promise((done) => setTimeout(done, 900))]);
        if (scrollY < 40) cutHero();
        for (const said of document.querySelectorAll(".said")) {
            if (said.getBoundingClientRect().top > innerHeight * 0.75) cutTake(said);
        }
    } finally {
        root.classList.remove("threading");
    }
    const width = innerWidth;
    addEventListener("resize", () => innerWidth !== width && finishAll());
    addEventListener("beforeprint", finishAll);
    still.addEventListener("change", finishAll);
});
