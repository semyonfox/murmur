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

function dye(piece, tape, colours, start, length) {
    const paint = (element, from, to) =>
        play(element, [[0, from], [start, from], [Math.min(start + 160, length - 1), to], [length, to]], length);
    return [
        paint(piece, { backgroundColor: tape.backgroundColor, color: tape.color, borderColor: "#0000", boxShadow: "0 0 0 0 #0000" }, colours),
        ...[...piece.querySelectorAll("svg")].map((wave) => paint(wave, { color: tape.wave }, { color: colours.color })),
    ];
}

function cutHero() {
    const length = 3400;
    const [snip, down, up] = [700, 1500, 2080];
    const [shut1, shut2] = [[960, 1260], [2440, 2780]];
    const bench = document.querySelector(".bench");
    const row = (run) => ({ top: run.offsetTop + bench.querySelector(".tape").offsetTop, tall: run.offsetHeight });
    const blade = bench.querySelector(".blade");
    const [um, wrong] = bench.querySelectorAll(".cut");
    const [firstRun, lastRun] = bench.querySelectorAll(".run");
    const [opening, first, second] = bench.querySelectorAll(".join");
    const [sentence, before] = [firstRun, lastRun].map((run) => run.querySelector(".piece"));
    const after = second.nextElementSibling;
    const oneRow = firstRun.offsetTop === lastRun.offsetTop;
    const slant = parseFloat(getComputedStyle(after).marginLeft) * -2;
    const line = first.offsetWidth - slant;
    const left = bench.getBoundingClientRect().left;
    const middle = (join) => join.getBoundingClientRect().left - left + join.offsetWidth / 2;
    const start = bench.querySelector(".tape").offsetLeft;
    const seam = middle(first);
    const style = getComputedStyle(after);
    const tape = { backgroundColor: style.backgroundColor, color: style.color, wave: getComputedStyle(after.querySelector("svg")).color };
    const gap1 = um.offsetWidth - slant / 2 - 2;
    const gap2 = wrong.offsetWidth - slant - 3;
    const carried = oneRow ? gap1 : 0;
    const ease = "cubic-bezier(.65, 0, .3, 1)";

    const shift = (one, two, y = 0) => [
        [0, { translate: `${one + two}px ${y}px` }],
        [shut1[0], { translate: `${one + two}px ${y}px`, easing: ease }],
        [shut1[1], { translate: `${two}px ${y}px` }],
        [shut2[0], { translate: `${two}px ${y}px`, easing: ease }],
        [shut2[1], { translate: `0px ${y}px` }],
        [length, { translate: `0px ${y}px` }],
    ];
    for (const part of [opening, sentence]) play(part, shift(gap1, 0), length);
    play(before, shift(carried, 0), length);
    play(first, shift(carried, 0), length);
    for (const part of [after, after.nextElementSibling, second]) play(part, shift(carried, gap2), length);

    const strip = (from, to) => {
        const edge = (at, x) => `${x + slant * (1 - at)}px ${at * 100}%`;
        return { clipPath: `polygon(${edge(from, 0)}, ${edge(from, line)}, ${edge(to, line)}, ${edge(to, 0)})` };
    };
    const draw = (join, hidden, time) => play(join, [
        [0, hidden], [time + 60, hidden], [time + 190, strip(0, 1)], [length, strip(0, 1)],
    ], length);
    draw(opening, strip(0, 0), snip);
    draw(first, strip(0, 0), down);
    draw(second, strip(1, 1), up);

    const top = (part) => {
        const box = part.getBoundingClientRect();
        return (box.top + box.bottom - parseFloat(getComputedStyle(part).height)) / 2;
    };
    const snap = (y) => Math.round(y * devicePixelRatio) / devicePixelRatio;
    const drop = (piece, x, run, time, waiting) => {
        const inner = piece.querySelector(".piece");
        const from = { x: x - piece.offsetLeft, y: snap(top(run)) - top(piece) };
        const angle = angleOf(piece);
        const held = waiting.filter(([at]) => at < time).map(([at, dx]) => [at, { translate: `${from.x + dx}px ${from.y}px`, rotate: "0deg", easing: ease }]);
        play(piece, [...held, ...fall(time, from, angle), [length, { translate: "0px 0px", rotate: `${angle}deg` }]], length);
        const layer = getComputedStyle(piece).zIndex;
        play(piece, [[0, { zIndex: layer }], [time + 150, { zIndex: layer }], [time + 151, { zIndex: 4 }], [length, { zIndex: 4 }]], length);
        const loose = getComputedStyle(piece).filter;
        const flat = "drop-shadow(#0000 0 0 0) drop-shadow(#0000 0 0 0)";
        play(piece, [[0, { filter: flat }], [time, { filter: flat }], [time + 160, { filter: loose }], [length, { filter: loose }]], length);
        for (const word of inner.querySelectorAll("span")) {
            play(word, [[0, { textDecorationColor: "#0000" }], [time, { textDecorationColor: "#0000" }], [time + 200, { textDecorationColor: tape.wave }]], time + 200);
        }
        dye(inner, tape, coloursOf(inner), time, length);
    };
    drop(um, start, firstRun, snip + 190, [[0, 0]]);
    drop(wrong, seam - slant / 2 - 1, lastRun, up + 170, [[0, carried], [shut1[0], carried], [shut1[1], 0]]);

    root.classList.add("cutting");
    const [wide, tall] = [blade.getBoundingClientRect().width, blade.getBoundingClientRect().height];
    const lean = Math.atan2(slant, sentence.offsetHeight);
    const spot = (x, run, level, opacity = 1, easing = "linear") => {
        const { top, tall: height } = row(run);
        const y = top + height / 2 + level * (height + tall) / 2;
        return {
            translate: `${x - (y - top - height / 2) * Math.tan(lean) - (wide / 2) * (1 - Math.cos(lean))}px ${y - tall / 2 + (wide / 2) * Math.sin(lean)}px`,
            rotate: `${lean}rad`,
            opacity,
            easing,
        };
    };
    const strike = "cubic-bezier(.6, 0, .9, .7)";
    const seat = seam + gap2;
    const visit = play(blade, [
        [0, spot(start + gap1, firstRun, -1.3, 0)],
        [380, spot(start + gap1, firstRun, -1.3, 0, "ease-out")],
        [530, spot(start + gap1, firstRun, -1, 1, "ease-in-out")],
        [snip, spot(start + gap1, firstRun, -1.12, 1, strike)],
        [snip + 200, spot(start + gap1, firstRun, 0.75, 1)],
        [snip + 320, spot(start + gap1, firstRun, 1.25, 0)],
        [snip + 321, spot(seam, lastRun, -1.3, 0)],
        [1180, spot(seam, lastRun, -1.3, 0, "ease-out")],
        [1330, spot(seam, lastRun, -1, 1, "ease-in-out")],
        [down, spot(seam, lastRun, -1.12, 1, strike)],
        [down + 200, spot(seam, lastRun, 0.75, 1)],
        [down + 250, spot(seam, lastRun, 0.78, 1, "ease-in-out")],
        [up - 50, spot(seat, lastRun, 0.78, 1)],
        [up, spot(seat, lastRun, 0.82, 1, strike)],
        [up + 230, spot(seat, lastRun, -1, 1, "ease-out")],
        [up + 380, spot(seat, lastRun, -1.3, 0)],
        [length, spot(seat, lastRun, -1.3, 0)],
    ], length);
    visit.finished.then(() => root.classList.remove("cutting"), () => {});

    play(bench.querySelector(".message"), [
        [0, { opacity: 0 }], [shut2[1], { opacity: 0 }], [shut2[1] + 220, { opacity: 1 }], [length, { opacity: 1 }],
    ], length);
}

function looseWords() {
    const tape = document.querySelector(".tape");
    const pieces = [...document.querySelectorAll(".cut")].map((element) => ({ element, gone: false, motion: null, frame: 0 }));
    const ledge = 14;

    const measure = () => {
        for (const piece of pieces) {
            piece.y = 0;
            for (let part = piece.element; part; part = part.offsetParent) piece.y += part.offsetTop;
        }
    };

    const reset = (piece) => {
        cancelAnimationFrame(piece.frame);
        piece.motion?.cancel();
        piece.motion = null;
        piece.element.removeAttribute("style");
    };

    const tip = (piece, turn, wait) => {
        const { element, y } = piece;
        if (scrollY > y + innerHeight / 2) {
            element.style.visibility = "hidden";
            return;
        }
        const angle = angleOf(element);
        const size = Math.max(element.offsetWidth, element.offsetHeight);
        const top = Math.max(y - scrollY, ledge);
        let begun = 0;
        const step = (now) => {
            begun ||= now;
            const t = Math.max(0, now - begun - wait) / 1000;
            const tilt = Math.min(1, t / 0.17);
            const drop = Math.max(0, t - 0.12);
            const at = top + 7 * tilt * tilt + 1700 * drop * drop;
            if (at > innerHeight + size) {
                element.removeAttribute("style");
                element.style.visibility = "hidden";
                return;
            }
            element.style.translate = `${turn * (5 * tilt + 36 * drop)}px ${at + scrollY - y}px`;
            element.style.rotate = `${angle + turn * (13 * tilt * tilt + 115 * drop)}deg`;
            piece.frame = requestAnimationFrame(step);
        };
        piece.frame = requestAnimationFrame(step);
    };

    const back = (piece, wait) => {
        const above = tape.getBoundingClientRect().top + scrollY - piece.y;
        const path = fall(wait, { x: 0, y: above }, angleOf(piece.element));
        piece.motion = play(piece.element, [[0, path[0][1]], ...path], path.at(-1)[0]);
    };

    const check = () => {
        if (settled || root.classList.contains("cutting")) return;
        pieces.forEach((piece, i) => {
            const gone = scrollY + ledge - piece.y > (piece.gone ? -50 : 0);
            if (gone === piece.gone) return;
            piece.gone = gone;
            reset(piece);
            if (gone) tip(piece, i ? 1 : -1, i * 90);
            else back(piece, i * 90);
        });
    };

    measure();
    document.fonts.ready.then(measure);
    addEventListener("resize", measure);
    addEventListener("scroll", check, { passive: true });
    new MutationObserver(check).observe(root, { attributeFilter: ["class"] });
    return () => {
        for (const piece of pieces) {
            reset(piece);
            piece.gone = false;
        }
    };
}

function spell(said) {
    const holes = said.querySelectorAll("b");
    const animations = [...document.querySelectorAll(".name b")].flatMap((tile, i) => {
        const hole = holes[i].getBoundingClientRect();
        const slot = tile.getBoundingClientRect();
        const from = {
            x: hole.left + hole.width / 2 - slot.left - slot.width / 2,
            y: hole.top + hole.height / 2 - slot.top - slot.height / 2,
        };
        const start = 200 + i * 130;
        const path = fall(start, from, angleOf(tile));
        const total = path.at(-1)[0];
        const { backgroundColor, color, boxShadow } = getComputedStyle(holes[i]);
        const strip = getComputedStyle(said);
        const uncut = { backgroundColor: strip.backgroundColor, color: strip.color, boxShadow: "inset 0 0 0 1px #0000" };
        const cut = { backgroundColor, color, boxShadow };
        return [
            play(tile, [[0, path[0][1]], ...path], total),
            play(tile, [[0, { opacity: 0 }], [start, { opacity: 0 }], [start, { opacity: 1 }], [total, { opacity: 1 }]], total),
            play(holes[i], [[0, uncut], [start, uncut], [start, cut], [total, cut]], total),
            ...dye(tile, { backgroundColor: strip.backgroundColor, color: strip.color }, coloursOf(tile), start, total),
        ];
    });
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
    const status = document.querySelector("footer [role=status]");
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
    const pickUp = looseWords();
    const again = document.querySelector(".again");
    again.hidden = false;
    again.addEventListener("click", () => {
        for (const animation of [...running]) if (animation.playState === "running") animation.finish();
        pickUp();
        cutHero();
        document.querySelector(".tape").scrollIntoView({ block: "nearest" });
    });
    try {
        await Promise.race([document.fonts.load("700 1em Figtree"), new Promise((done) => setTimeout(done, 900))]);
        if (scrollY < 40) cutHero();
        const said = document.querySelector(".said");
        if (said.getBoundingClientRect().top > innerHeight * 0.75) spell(said);
    } finally {
        root.classList.remove("threading");
    }
    const width = innerWidth;
    const stop = () => {
        finishAll();
        pickUp();
    };
    addEventListener("resize", () => innerWidth !== width && stop());
    addEventListener("beforeprint", stop);
    still.addEventListener("change", stop);
});
