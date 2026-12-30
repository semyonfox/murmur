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
    const length = 3000;
    const [touch, through, end] = [860, 1010, 1420];
    const [open, shut] = [1660, 2020];
    const bench = document.querySelector(".bench");
    const blade = bench.querySelector(".blade");
    const wrong = bench.querySelector(".cut + .cut");
    const row = bench.querySelector(".run + .run");
    const [first, second] = bench.querySelectorAll(".join");
    const after = second.nextElementSibling;
    const style = getComputedStyle(after);
    const tape = { backgroundColor: style.backgroundColor, color: style.color, wave: getComputedStyle(after.querySelector("svg")).color };
    const wide = wrong.offsetWidth - 2;
    const seam = after.getBoundingClientRect().left - bench.getBoundingClientRect().left;
    const ease = "cubic-bezier(.65, 0, .3, 1)";
    const glide = (t) => t * t * (3 - 2 * t);

    for (const part of [after, after.nextElementSibling]) {
        play(part, [
            [0, { translate: `${wide}px` }],
            [open, { translate: `${wide}px`, easing: ease }],
            [shut, { translate: "0px" }],
            [length, { translate: "0px" }],
        ], length);
    }

    const drawn = [
        [0, { clipPath: "inset(0 0 100% 0)" }],
        [touch, { clipPath: "inset(0 0 100% 0)" }],
        [through, { clipPath: "inset(0 0 0% 0)" }],
        [length, { clipPath: "inset(0 0 0% 0)" }],
    ];
    const along = [];
    for (let step = 0; step <= 10; step += 1) {
        along.push([through + (end - through) * (step / 10), wide * glide(step / 10)]);
    }
    play(first, drawn, length);
    play(second, drawn, length);
    play(second, [
        [0, { translate: "0px" }],
        ...along.map(([time, x]) => [time, { translate: `${x}px` }]),
        [open, { translate: `${wide}px`, easing: ease }],
        [shut, { translate: "0px" }],
        [length, { translate: "0px" }],
    ], length);

    const from = { x: seam - wrong.offsetLeft, y: row.offsetTop - wrong.offsetTop + bench.querySelector(".tape").offsetTop };
    const angle = angleOf(wrong);
    const path = fall(end, from, angle);
    play(wrong, [[0, path[0][1]], ...path, [length, { translate: "0px 0px", rotate: `${angle}deg` }]], length);
    for (const word of wrong.querySelectorAll("span")) {
        play(word, [[0, { textDecorationColor: "#0000" }], [end, { textDecorationColor: "#0000" }], [end + 200, { textDecorationColor: tape.wave }]], end + 200);
    }
    dye(wrong, tape, coloursOf(wrong), end, length);

    root.classList.add("cutting");
    const tall = blade.getBoundingClientRect().height;
    const above = row.offsetTop - tall * 1.05;
    const level = row.offsetTop + row.offsetHeight - tall * 0.82;
    const spot = (x, y, lean, easing = "linear", opacity = 1) => ({ translate: `${seam + x}px ${y}px`, rotate: `${lean}deg`, opacity, easing });
    const visit = play(blade, [
        [0, spot(0, above - tall * 0.3, 8, "linear", 0)],
        [460, spot(0, above - tall * 0.3, 8, "ease-out", 0)],
        [620, spot(0, above, 8, "ease-in-out")],
        [760, spot(0, above - tall * 0.12, 11, "cubic-bezier(.6, 0, .9, .7)")],
        [through, spot(0, level, 3)],
        ...along.slice(1).map(([time, x], i) => [time, spot(x, level + tall * 0.12 * ((i + 1) / 10) ** 2, 3 - 9 * ((i + 1) / 10))]),
        [end + 220, spot(wide + tall * 0.35, level + tall * 0.75, -16, "linear", 0)],
        [length, spot(wide + tall * 0.35, level + tall * 0.75, -16, "linear", 0)],
    ], length);
    visit.finished.then(() => root.classList.remove("cutting"), () => {});

    play(bench.querySelector(".message"), [
        [0, { opacity: 0 }], [shut + 60, { opacity: 0 }], [shut + 300, { opacity: 1 }], [length, { opacity: 1 }],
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
