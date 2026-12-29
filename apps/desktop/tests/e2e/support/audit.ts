import type { Page } from "@playwright/test";

/**
 * Checks what is on screen for problems a person with low vision, a screen reader or a
 * narrow window would hit. Written by hand because axe-core is MPL-2.0, which the
 * license allowlist does not include. It is not a replacement for a screen reader test.
 */
export async function audit(page: Page): Promise<string[]> {
  // Colours are measured, so running transitions must be over.
  await page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished.catch(() => {}))));
  return page.evaluate(() => {
    type Rgba = [number, number, number, number];
    const problems = new Set<string>();
    const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    if (!ctx) throw new Error("No canvas");

    const cache = new Map<string, Rgba>();
    const parse = (color: string): Rgba => {
      let rgba = cache.get(color);
      if (!rgba) {
        ctx.clearRect(0, 0, 1, 1);
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, 1, 1);
        const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
        rgba = [r, g, b, a / 255];
        cache.set(color, rgba);
      }
      return rgba;
    };
    const over = (top: Rgba, below: Rgba, opacity = 1): Rgba => {
      const a = top[3] * opacity;
      return [0, 1, 2].map((i) => top[i] * a + below[i] * (1 - a)).concat(1) as Rgba;
    };
    const luminance = (c: Rgba) => {
      const [r, g, b] = c.slice(0, 3).map((v) => {
        const s = v / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const contrast = (a: Rgba, b: Rgba) => {
      const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
      return (hi + 0.05) / (lo + 0.05);
    };
    const chain = (el: Element) => {
      const list: Element[] = [];
      for (let node: Element | null = el; node; node = node.parentElement) list.unshift(node);
      return list;
    };
    const backdrop = (el: Element) =>
      chain(el).reduce<Rgba>(
        (below, node) => over(parse(getComputedStyle(node).backgroundColor), below),
        [255, 255, 255, 1],
      );
    const opacityOf = (el: Element) =>
      chain(el).reduce((o, node) => o * Number(getComputedStyle(node).opacity), 1);
    const visible = (el: Element) => {
      const box = el.getBoundingClientRect();
      return el.checkVisibility({ visibilityProperty: true }) && box.width > 1 && box.height > 1;
    };
    const describe = (el: Element) => {
      const text = (el.getAttribute("aria-label") ?? el.textContent ?? "").trim().slice(0, 40);
      return `<${el.tagName.toLowerCase()}> "${text}"`;
    };
    // A dialog hides the rest of the page, so only the dialog is checked while one is open.
    const root = document.querySelector('[role="dialog"]') ?? document.body;
    // WCAG exempts disabled controls, and the label text that belongs to them.
    const isDisabled = (el: Element) => {
      if (el.closest(":disabled, [aria-disabled=true]")) return true;
      return Boolean(el.closest("label")?.querySelector(":disabled"));
    };

    // 1. Text contrast, including text drawn inside charts and placeholders.
    const checkContrast = (el: Element, style: CSSStyleDeclaration, color: string) => {
      const background = backdrop(el);
      const ratio = contrast(over(parse(color), background, opacityOf(el)), background);
      const size = parseFloat(style.fontSize);
      const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
      if (ratio < (large ? 3 : 4.5)) problems.add(`contrast ${ratio.toFixed(2)}: ${describe(el)}`);
    };
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const el = walker.currentNode.parentElement;
      if (!el || !walker.currentNode.textContent?.trim() || !visible(el) || isDisabled(el)) continue;
      if (el.closest('[aria-hidden="true"], option')) continue;
      const style = getComputedStyle(el);
      checkContrast(el, style, el instanceof SVGElement ? style.fill : style.color);
    }
    for (const el of root.querySelectorAll<HTMLInputElement>("input, select")) {
      if (!visible(el) || isDisabled(el) || el.type === "checkbox") continue;
      checkContrast(el, getComputedStyle(el), getComputedStyle(el).color);
      if (el.placeholder && !el.value) {
        const style = getComputedStyle(el, "::placeholder");
        checkContrast(el, style, style.color);
      }
    }

    // 2. Every control has a name; names are not put on elements that cannot have one.
    for (const el of root.querySelectorAll<HTMLElement>(
      "button, input, select, textarea, a[href], [role=slider], [role=switch], [role=tab], [role=dialog]",
    )) {
      const labels = (el as HTMLInputElement).labels;
      const named =
        el.getAttribute("aria-label")?.trim() ||
        el.getAttribute("aria-labelledby") ||
        (el.matches("input, select") ? labels?.length : el.textContent?.trim());
      if (visible(el) && !named) problems.add(`no name: ${el.outerHTML.slice(0, 100)}`);
    }
    for (const el of root.querySelectorAll("div[aria-label]:not([role]), span[aria-label]:not([role])")) {
      problems.add(`aria-label without a role: ${describe(el)}`);
    }

    // 3. Structure.
    let previous = root === document.body ? 0 : 1;
    for (const el of root.querySelectorAll("h1, h2, h3, h4, h5, h6")) {
      if (!visible(el)) continue;
      const level = Number(el.tagName[1]);
      if (level > previous + 1) problems.add(`heading jumps to h${level}: ${describe(el)}`);
      previous = level;
    }
    const ids = [...document.querySelectorAll("[id]")].map((el) => el.id);
    for (const id of ids.filter((v, i) => ids.indexOf(v) !== i)) problems.add(`duplicate id ${id}`);

    // 4. Nothing is cut off sideways, unless it is inside its own horizontal scroller.
    for (const el of root.querySelectorAll("*")) {
      if (!visible(el) || el.closest("svg")) continue;
      const scroller = chain(el)
        .slice(0, -1)
        .some((node) => !node.matches("main") && getComputedStyle(node).overflowX === "auto" && node.matches("div"));
      const box = el.getBoundingClientRect();
      if (!scroller && box.right > document.documentElement.clientWidth + 1) {
        problems.add(`overflows by ${Math.round(box.right - document.documentElement.clientWidth)}px: ${describe(el)}`);
      }
    }
    for (const el of root.querySelectorAll("section")) {
      const extra = el.scrollWidth - el.clientWidth;
      if (visible(el) && extra > 1) problems.add(`content leaves its panel by ${extra}px: ${describe(el)}`);
    }
    return [...problems];
  });
}
