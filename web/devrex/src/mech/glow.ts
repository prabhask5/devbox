// The glow of DevRex's lights is a blur, and a blur is by far the dearest thing to draw: once for each
// light, on every frame. So each is drawn once, by the browser's own blur, and kept as a picture. Until
// the picture is there the blur itself stands in its place, and the two look the same.

const SVG = "http://www.w3.org/2000/svg";
/** Pixels for a unit of the drawing: more than any screen shows it in, and a blur has no fine lines. */
const FINE = 3;

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
/** What glows: the blurred shape, where its blur ends, and how far it is blurred. */
export interface Light {
  shape: string;
  box: Box;
  soft: number;
}

/** The part of the drawing a blur reaches, as the filters of rig.svg say it: so much of its own size. */
export const reach = (x: number, y: number, w: number, h: number, more: number): Box => ({
  x: x - w * more,
  y: y - h * more,
  w: w * (1 + 2 * more),
  h: h * (1 + 2 * more),
});

const kept = new Map<string, string | undefined>();

async function make({ shape, box, soft }: Light, key: string): Promise<void> {
  const at = `x="${String(box.x)}" y="${String(box.y)}" width="${String(box.w)}" height="${String(box.h)}"`;
  const w = Math.ceil(box.w * FINE);
  const h = Math.ceil(box.h * FINE);
  const page = `<svg xmlns="${SVG}" width="${String(w)}" height="${String(h)}" viewBox="${String(box.x)} ${String(box.y)} ${String(box.w)} ${String(box.h)}" preserveAspectRatio="none"><filter id="f" filterUnits="userSpaceOnUse" ${at}><feGaussianBlur stdDeviation="${String(soft)}"/></filter><g filter="url(#f)">${shape}</g></svg>`;
  const picture = new Image(w, h);
  picture.src = `data:image/svg+xml,${encodeURIComponent(page)}`;
  await picture.decode();
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const on = canvas.getContext("2d");
  if (on === null) return;
  on.drawImage(picture, 0, 0, w, h);
  kept.set(key, canvas.toDataURL());
}

/** The picture of a light, once there is one. */
function pictureOf(light: Light): string | undefined {
  const key = `${light.shape} ${String(light.soft)}`;
  if (!kept.has(key)) {
    kept.set(key, undefined); // asked for once: where it can't be made the blur stays
    void make(light, key).catch(() => undefined);
  }
  return kept.get(key);
}

/** One light in a drawing: `blurred` is what the drawing has there. */
export class Glow {
  private readonly image = document.createElementNS(SVG, "image");
  private is = "";

  constructor(private readonly blurred: SVGElement) {
    this.image.setAttribute("preserveAspectRatio", "none");
    this.image.setAttribute("opacity", blurred.getAttribute("opacity") ?? "1");
    this.image.style.display = "none";
    blurred.before(this.image);
  }

  /** Shows it, moved and grown as `transform` says. False while the drawing's own blur has to. */
  show(light: Light, transform = ""): boolean {
    const href = pictureOf(light);
    if (href === undefined) {
      if (this.is !== "") {
        this.is = "";
        this.image.style.display = "none";
        this.blurred.style.display = "";
      }
      return false;
    }
    if (this.is !== href) {
      if (this.is === "") {
        this.image.style.display = "";
        this.blurred.style.display = "none";
      }
      this.is = href;
      const { x, y, w, h } = light.box;
      this.image.setAttribute("href", href);
      this.image.setAttribute("x", String(x));
      this.image.setAttribute("y", String(y));
      this.image.setAttribute("width", String(w));
      this.image.setAttribute("height", String(h));
    }
    if (this.image.getAttribute("transform") !== transform)
      this.image.setAttribute("transform", transform);
    return true;
  }
}
