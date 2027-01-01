#include <metal_stdlib>
using namespace metal;

// How he looks: white enamel under soft boxes, and his own light. The same numbers as in `Tree.swift` and `Air.swift`.

struct Corner {
  packed_float3 place;
  uint slot;
  packed_float3 normal;
  uchar4 colour;
};
struct Slot {
  float4x4 world;
  float4 colour;
  float4 glow;
  float4 look;  // rough, metal, kind
};
struct Speck {
  float4 place;  // and its size
  float4 colour;
  float4 look;  // 0 a soft dot, 1 a ring on the floor, 2 a ring on the glass; how thick
};
struct Air {
  float4x4 sight;  // from the world to the picture
  float4x4 key;    // from the world to the shadow map
  float4 eye;      // and 1 by day
  float4 right;  // and how much he stands on the floor
  float4 up;
  float4 keyWay;  // to the key light, and how strong it is
  float4 tint;    // his light, and the rim's strength
  float4 heart;
  float4 nape;
  float4 gaze;
  float4 gazeWay;
  float4 ground;  // how much of it, how far it went by, whether it goes, how much his heart lights it
  float4 tone;    // exposure, the boxes' strength, the shadow's on the floor, whether there is a shadow map
  float4 sky[9];  // the boxes' light from every side, for what is not polished
};

struct Point {
  float4 position [[position]];
  float3 world;
  float3 normal;
  float3 local;
  float4 colour;
  float4 glow;
  float4 look;
  float4 clip;
};

constant float pi = 3.14159265;

static float3 screen(float3 c) {
  c = clamp(c, 0.0, 1.0);
  return select(1.055 * pow(c, float3(1.0 / 2.4)) - 0.055, c * 12.92, c <= float3(0.0031308));
}
static float3 film(float3 c, float exposure) {
  c *= exposure / 0.6;
  float3 v = float3(
    dot(c, float3(0.59719, 0.35458, 0.04823)), dot(c, float3(0.07600, 0.90834, 0.01566)),
    dot(c, float3(0.02840, 0.13383, 0.83777)));
  v = (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.4329510) + 0.238081);
  return clamp(
    float3(
      dot(v, float3(1.60475, -0.53108, -0.07367)), dot(v, float3(-0.10208, 1.10813, -0.00605)),
      dot(v, float3(-0.00327, -0.07276, 1.07602))), 0.0, 1.0);
}

// MARK: the room he stands in: soft boxes of light

static float within(float x, float half_, float blur) {
  return smoothstep(-blur, blur, half_ - x) - smoothstep(-blur, blur, -half_ - x);
}
static float3 box(
  float3 way, float3 at, float3 across, float w, float h, float3 colour, float rough
) {
  float far = length(at);
  float3 n = at / far;
  float c = dot(way, n);
  if (c < 0.02) return float3(0.0);
  float3 up = cross(n, across);
  float3 p = way * (far / c);
  float blur = far * (0.03 + rough * rough * 1.6);
  return colour * within(dot(p, across), w * 0.5, blur) * within(dot(p, up), h * 0.5, blur);
}
static float3 room(float3 d, float rough) {
  float3 c = float3(0.0052, 0.008, 0.0273);
  c += box(d, float3(3, 6, 3), float3(0.7071, 0, -0.7071), 6, 2.2, float3(11), rough);
  c += box(d, float3(6.5, 2.5, 1), float3(0.1521, 0, -0.9884), 1.2, 5, float3(7), rough);
  c += box(d, float3(-6, 2, 3.5), float3(0.5039, 0, 0.8638), 1.6, 5, float3(3.69, 3.96, 5), rough);
  c += box(d, float3(-6, 1, -3), float3(-0.4472, 0, 0.8944), 2.4, 6, float3(0.5, 1.45, 1.12), rough);
  c += box(d, float3(2, 2, -7), float3(-0.9615, 0, -0.2747), 5, 1.6, float3(1.26, 1.07, 2.17), rough);
  c += box(d, float3(0, -5, 0), float3(1, 0, 0), 12, 12, float3(0.0182, 0.0266, 0.0918), rough);
  return c;
}
static float3 around(constant Air &air, float3 n) {
  float3 c = air.sky[0].xyz + air.sky[1].xyz * n.y + air.sky[2].xyz * n.z + air.sky[3].xyz * n.x;
  c += air.sky[4].xyz * (n.x * n.y) + air.sky[5].xyz * (n.y * n.z);
  c += air.sky[6].xyz * (3 * n.z * n.z - 1) + air.sky[7].xyz * (n.x * n.z);
  c += air.sky[8].xyz * (n.x * n.x - n.y * n.y);
  return max(c, 0.0);
}

// MARK: surfaces

struct Surface {
  float3 normal;
  float3 view;
  float3 flat_;  // what it throws back of a light, without shine
  float3 shine;  // and straight on
  float rough;
};
static float3 lit(Surface s, float3 way, float3 light) {
  float nl = saturate(dot(s.normal, way));
  if (nl <= 0) return float3(0.0);
  float3 h = normalize(way + s.view);
  float nv = saturate(dot(s.normal, s.view));
  float nh = saturate(dot(s.normal, h));
  float vh = saturate(dot(s.view, h));
  float a = s.rough * s.rough;
  float a2 = a * a;
  float d = nh * nh * (a2 - 1) + 1;
  float v = 0.5 / max(nl * sqrt(a2 + (1 - a2) * nv * nv) + nv * sqrt(a2 + (1 - a2) * nl * nl), 1e-4);
  float3 f = s.shine + (1 - s.shine) * pow(1 - vh, 5.0);
  return light * nl * (s.flat_ / pi + f * (v * a2 / (pi * d * d)));
}
static float fade(float far, float reach, float power) {
  float q = far / reach;
  float e = saturate(1 - q * q * q * q);
  return e * e / max(pow(far, power), 0.01);
}

static float shaded(
  constant Air &air, depth2d<float> map, sampler edge, float3 world, float3 normal
) {
  if (air.tone.w < 0.5) return 1;
  float4 p = air.key * float4(world + normal * 0.03, 1);
  float2 uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
  if (any(uv < float2(0.0)) || any(uv > float2(1.0))) return 1;
  float sum = 0;
  for (int i = -1; i <= 1; i++)
    for (int j = -1; j <= 1; j++)
      sum += map.sample_compare(edge, uv + float2(i, j) * (1.4 / 1024), p.z - 0.002);
  return sum / 9;
}

vertex Point rexCorner(
  uint id [[vertex_id]], const device Corner *corners [[buffer(0)]],
  const device Slot *slots [[buffer(1)]], constant Air &air [[buffer(2)]]
) {
  Corner c = corners[id];
  Slot s = slots[c.slot];
  float3 p = float3(c.place);
  float3 n = float3(c.normal);
  float kind = s.look.z;
  Point o;
  float4 w;
  if (kind > 2.5 && kind < 3.5) {
    // a shine faces who looks, as large as its place is
    w = s.world * float4(0, 0, 0, 1);
    w.xyz += air.right.xyz * (p.x * length(s.world[0].xyz)) + air.up.xyz * (p.y * length(s.world[1].xyz));
    n = air.eye.xyz - w.xyz;
  } else {
    if (kind > 4.5) {
      float slant = p.y > 0.05 ? p.x * s.glow.z : 0;
      float high = p.y * s.glow.y + slant + s.glow.w * (2 * p.x * p.x - 1);
      p = float3(p.x * s.glow.x * (1 - 0.05 * p.y), high, -0.02 * high);
    }
    w = s.world * float4(p, 1);
    float3 a = s.world[0].xyz, b = s.world[1].xyz, d = s.world[2].xyz;
    n = a * (n.x / max(dot(a, a), 1e-9)) + b * (n.y / max(dot(b, b), 1e-9)) + d * (n.z / max(dot(d, d), 1e-9));
  }
  o.position = air.sight * w;
  o.clip = o.position;
  o.world = w.xyz;
  o.normal = n;
  o.local = float3(c.place);
  o.colour = float4(s.colour.xyz, s.colour.w);
  if (kind > 0.5 && kind < 1.5) o.colour.xyz = float3(c.colour.xyz) / 255.0;
  o.glow = s.glow;
  o.look = s.look;
  if (kind > 2.5 && kind < 3.5) o.local = sign(o.local);
  return o;
}

vertex float4 rexShadow(
  uint id [[vertex_id]], const device Corner *corners [[buffer(0)]],
  const device Slot *slots [[buffer(1)]], constant Air &air [[buffer(2)]]
) {
  Corner c = corners[id];
  return air.key * (slots[c.slot].world * float4(float3(c.place), 1));
}

fragment float4 rexSolid(
  Point in [[stage_in]], constant Air &air [[buffer(2)]], depth2d<float> map [[texture(0)]],
  sampler edge [[sampler(0)]]
) {
  float kind = in.look.z;
  if (kind > 1.5) return float4(screen(in.colour.xyz), 1);
  float3 n = normalize(in.normal);
  float3 v = normalize(air.eye.xyz - in.world);
  float3 key = air.keyWay.xyz;
  if (kind > 0.5) {
    // A fin, or the reactor: the web's mint, deep at the foot and bright at the point. It is lit from inside, so that
    // no lamp washes it out; only its facets differ a little.
    float h = saturate((in.colour.x - 0.0137) / 0.2);
    float3 other = in.glow.xyz * (0.55 + 0.55 * h) + 0.22 * h * h;
    float3 c = mix(other, in.colour.xyz, in.look.y);
    float facet = 0.84 + 0.34 * saturate(dot(n, key)) + 0.1 * saturate(dot(n, v));
    c *= facet * in.colour.w;
    float3 off = float3(0.061, 0.0865, 0.159) * (0.5 + 0.9 * saturate(dot(n, key)));
    float gleam = pow(saturate(dot(n, normalize(key + v))), 40.0) * 0.25;
    return float4(screen(mix(off, c, saturate(in.look.x)) + gleam), 1);
  }
  Surface s;
  s.normal = n;
  s.view = v;
  s.rough = max(in.look.x, 0.0525);
  s.flat_ = in.colour.xyz * (1 - in.look.y);
  s.shine = mix(float3(0.04), in.colour.xyz, in.look.y);
  // By day the ground is as light as he is: what of him looks down takes the web's steel blue, as in its drawing.
  float below = smoothstep(0.55, -0.75, n.y);
  s.flat_ *= mix(float3(1.0), float3(0.42, 0.50, 0.64), below * mix(0.25, 1.0, air.eye.w));
  float3 c = lit(s, key, float3(0.896, 0.921, 1.0) * air.keyWay.w * shaded(air, map, edge, in.world, n));
  c += lit(s, float3(-0.5145, 0.4410, -0.7350), float3(0.275, 0.807, 0.624) * air.tint.w);
  c += lit(s, float3(0.8422, 0.3369, -0.4211), float3(0.527, 0.445, 0.905) * air.gazeWay.w);
  float3 d = air.heart.xyz - in.world;
  float far = length(d);
  c += lit(s, d / far, air.tint.xyz * air.heart.w * fade(far, 4.2, 1.7));
  d = air.nape.xyz - in.world;
  far = length(d);
  c += lit(s, d / far, air.tint.xyz * air.nape.w * fade(far, 2.6, 1.6));
  d = air.gaze.xyz - in.world;
  far = length(d);
  float cone = smoothstep(0.9131, 0.9945, dot(d / far, -air.gazeWay.xyz));
  c += lit(s, d / far, air.tint.xyz * air.gaze.w * cone * fade(far, 9, 1.1));
  // what he mirrors of the room
  float nv = saturate(dot(n, v));
  float4 r = s.rough * float4(-1, -0.0275, -0.572, 0.022) + float4(1, 0.0425, 1.04, -0.04);
  float a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
  float3 mirrored = s.shine * (-1.04 * a + r.z) + 1.04 * a + r.w;
  c += air.tone.y * (s.flat_ * around(air, n) + mirrored * room(reflect(-v, n), s.rough));
  c += in.glow.xyz;
  return float4(screen(film(c, air.tone.x)), 1);
}

static float shine(float r) {
  return r < 0.3 ? mix(1.0, 0.38, r / 0.3) : 0.38 * saturate(1 - (r - 0.3) / 0.7);
}

// Light and floor are gone before the picture ends: nobody sees where it does.
static float margin(float4 clip) {
  float2 p = clip.xy / max(clip.w, 1e-4);
  return smoothstep(1.0, 0.72, max(abs(p.x), abs(p.y)));
}

// What is clear: colour times how much there is, and how much it hides of what is behind it.
fragment float4 rexClear(Point in [[stage_in]], constant Air &air [[buffer(2)]]) {
  float kind = in.look.z;
  float day = air.eye.w;
  float3 c = screen(in.colour.xyz);
  float a = in.colour.w;
  if (kind > 2.5 && kind < 3.5) {
    a *= shine(length(in.local.xy)) * margin(in.clip);
    return float4(c * a, a * mix(0.15, 0.8, day));
  }
  if (kind > 3.5 && kind < 4.5) {
    float f = pow(abs(dot(normalize(in.normal), normalize(air.eye.xyz - in.world))), 1.6);
    float z = in.local.z;
    a *= pow(1 - z, 1.5) * smoothstep(0.0, 0.03, z) * f * margin(in.clip);
    return float4(c * a, a * mix(0.1, 0.7, day));
  }
  return float4(c * a, a);
}

vertex Point rexGround(uint id [[vertex_id]], constant Air &air [[buffer(2)]]) {
  float2 q = float2(id == 1 || id == 2 || id == 4 ? 4.5 : -4.5, id > 1 && id != 3 ? 4.5 : -4.5);
  Point o;
  o.world = float3(q.x, 0, q.y);
  o.position = air.sight * float4(o.world, 1);
  o.clip = o.position;
  o.normal = float3(0, 1, 0);
  o.local = o.world;
  o.colour = float4(0.0);
  o.glow = float4(0.0);
  o.look = float4(0.0);
  return o;
}

static float line(float v, float w) {
  float d = abs(fract(v - 0.5) - 0.5) / max(fwidth(v), 1e-5);
  return 1 - smoothstep(w - 0.5, w + 0.6, d);
}
fragment float4 rexFloor(
  Point in [[stage_in]], constant Air &air [[buffer(2)]], depth2d<float> map [[texture(0)]],
  sampler edge [[sampler(0)]]
) {
  float2 p = in.world.xz;
  float r = length(p);
  float here = smoothstep(3.7, 0.6, r) * margin(in.clip);
  float rings = line(r / 0.62, 0.55) * 0.5;
  rings += line(atan2(p.x, p.y) * 36 / 6.28318, 0.6) * step(0.86, fract(r / 0.62)) * step(1.0, r) * 0.8;
  float road = line((p.y + air.ground.y) / 0.62, 0.6) * step(abs(p.x), 1.5);
  road = (road + line((p.x + 1.5) / 3, 0.8) * step(abs(p.x), 1.6)) * 0.55;
  float l = mix(rings, road, air.ground.z);
  float glow = exp(-r * r * 1.25) * air.ground.w * 0.42;
  float3 under = mix(float3(0.0168, 0.0242, 0.0908), float3(0.546, 0.597, 0.761), air.eye.w);
  float3 c = mix(under + air.tint.xyz * glow, air.tint.xyz, l * 0.4);
  float a = saturate(here * (0.5 + l * 0.55) * 0.86 + glow * 0.35) * here * air.ground.x;
  float shade = (1 - shaded(air, map, edge, in.world, float3(0, 1, 0))) * air.tone.z * air.ground.x;
  shade *= smoothstep(4.4, 3.0, r) * margin(in.clip);
  // and where he touches the floor it is dark, as far out as the picture goes
  float2 q = (p - float2(0, -0.5)) / float2(1.0, 0.8);
  float2 m = in.clip.xy / max(in.clip.w, 1e-4);
  float under_ = exp(-dot(q, q) * 1.7) * air.right.w * smoothstep(1.0, 0.88, max(abs(m.x), abs(m.y)));
  shade = 1 - (1 - shade) * (1 - under_ * mix(0.6, 0.42, air.eye.w));
  return float4(c * a * (1 - shade) + float3(0.001, 0.0015, 0.005) * shade, a + shade * (1 - a));
}

// MARK: dust, steam, sparks, rings

struct SpeckPoint {
  float4 position [[position]];
  float2 local;
  float4 colour;
  float4 look;
};
vertex SpeckPoint rexSpeck(
  uint id [[vertex_id]], uint n [[instance_id]], const device Speck *specks [[buffer(0)]],
  constant Air &air [[buffer(2)]]
) {
  Speck s = specks[n];
  float2 q = float2(id == 1 || id == 2 || id == 4 ? 1.0 : -1.0, id > 1 && id != 3 ? 1.0 : -1.0);
  float3 a = s.look.x > 0.5 && s.look.x < 1.5 ? float3(1, 0, 0) : air.right.xyz;
  float3 b = s.look.x > 0.5 && s.look.x < 1.5 ? float3(0, 0, 1) : air.up.xyz;
  SpeckPoint o;
  o.position = air.sight * float4(s.place.xyz + (a * q.x + b * q.y) * s.place.w, 1);
  o.local = q;
  o.colour = s.colour;
  o.look = s.look;
  return o;
}
fragment float4 rexSpeckLight(SpeckPoint in [[stage_in]], constant Air &air [[buffer(2)]]) {
  float r = length(in.local);
  float a = in.colour.w;
  if (in.look.x > 0.5) {
    float w = max(fwidth(r), 1e-4);
    a *= smoothstep(1 - in.look.y - w, 1 - in.look.y + w, r) * (1 - smoothstep(1 - 2 * w, 1.0, r));
    return float4(in.colour.xyz * a, a * mix(0.2, 0.9, air.eye.w));
  }
  a *= shine(r);
  return float4(in.colour.xyz * a, a);
}
