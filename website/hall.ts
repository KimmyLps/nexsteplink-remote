/**
 * The server hall behind the first screen: one draw call per layer, no textures and no library.
 * The camera walks down the aisle towards the app window, which is ordinary HTML on top of the canvas.
 */

const vertex = `#version 300 es
precision highp float;
precision highp int;
uniform vec3 eye;      // where the camera stands
uniform vec2 lens;     // focal length, per axis
uniform vec2 shift;    // moves the vanishing point, in clip units
uniform float end;     // z of the app window
uniform int layer;     // 0 reflection, 1 floor, 2 racks, 3 cables
out vec3 at;
out vec2 uv;
flat out vec2 id;
flat out float front;
const vec2 Q[6] = vec2[6](vec2(0,0),vec2(1,0),vec2(1,1),vec2(0,0),vec2(1,1),vec2(0,1));
void main() {
  vec2 q = Q[gl_VertexID % 6];
  float side = (gl_InstanceID & 1) == 0 ? -1. : 1.;
  float k = float(gl_InstanceID >> 1);
  vec3 p;
  front = 0.;
  id = vec2(k, side);
  uv = q;
  if (layer == 1) {
    p = vec3(mix(-7., 7., q.x), 0., mix(3., end - 12., q.y));
  } else if (layer == 3) {
    float n = mod(k, 7.);
    p = vec3(side * (1.02 + n * .07) + (q.x - .5) * .012, 2.62 + .05 * sin(n * 2.4), mix(3., end - 2., q.y));
    if (k >= 7.) { p.x = side * (1.02 + n * .07) ; p.y += (q.x - .5) * .012; }
  } else {
    float z = 2.4 - k * .74;
    // The hall opens up around the window.
    float wall = z > end + 4. ? 1.5 : 2.75;
    if (gl_VertexID < 6) {
      p = vec3(side * wall, q.y * 2.3, z - q.x * .7);
    } else {
      p = vec3(side * (wall + q.x * 1.1), q.y * 2.3, z);
      front = 1.;
    }
    if (layer == 0) p.y = -p.y;
  }
  at = p;
  vec3 d = p - eye;
  float w = -d.z;
  gl_Position = vec4(d.xy * lens + shift * w, w * 1.004 - .2, w);
}`;

const fragment = `#version 300 es
precision highp float;
precision highp int;
in vec3 at;
in vec2 uv;
flat in vec2 id;
flat in float front;
uniform vec3 eye;
uniform float end, time, wave;
uniform int layer;
out vec4 color;
const vec3 NIGHT = vec3(.0235,.086,.106), LIGHT = vec3(.29,.83,.75);
float h(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float box(vec2 p, vec2 a, vec2 b) { vec2 w = fwidth(p); vec2 s = smoothstep(a - w, a + w, p) * (1. - smoothstep(b - w, b + w, p)); return s.x * s.y; }
void main() {
  float far = length(at - eye);
  float fog = exp(-far * .085);
  float glow = 1. / (1. + .32 * dot(at - vec3(0, 1.45, end), at - vec3(0, 1.45, end)));
  // A command in the window sends a wave of light back along the aisle.
  float crest = exp(-pow((at.z - (end + wave * 9.)) * .8, 2.)) * step(0., wave) * exp(-wave * .7);
  vec3 c;
  if (layer == 1) {
    vec2 g = abs(fract(at.xz / .6) - .5);
    vec2 w = fwidth(at.xz / .6);
    float line = (1. - smoothstep(0., 1.5 * w.x, .5 - g.x)) + (1. - smoothstep(0., 1.5 * w.y, .5 - g.y));
    line *= 1. - smoothstep(.1, .5, max(w.x, w.y));
    c = NIGHT * .62 + LIGHT * (line * .035 + glow * .42 + crest * .1);
    color = vec4(mix(NIGHT * .8, c, fog), .58);
    return;
  }
  if (layer == 3) {
    float n = h(id + 3.1);
    float run = fract(at.z * .055 + time * (.10 + n * .1) + n * 7.);
    float pulse = smoothstep(.9, .995, run) * (1. - smoothstep(.995, 1., run));
    color = vec4(LIGHT * (.10 + pulse * 1.5 + crest * .9) * fog, 1.);
    return;
  }
  vec3 body = NIGHT * 1.25;
  if (front > .5) {
    // The end of a row: a plain door with a handle.
    float seam = box(uv, vec2(.0, .0), vec2(.985, .99)) - box(uv, vec2(.03, .015), vec2(.95, .975));
    c = body * (.75 + .3 * uv.y) + LIGHT * (seam * .05 + box(uv, vec2(.07, .46), vec2(.085, .56)) * .3);
  } else {
    float rows = 30.;
    vec2 p = vec2(uv.x, uv.y * rows);
    float r = floor(p.y), y = fract(p.y), kind = h(vec2(r, id.x * 3.7 + id.y));
    float blur = smoothstep(.25, .9, fwidth(p.y));
    float face = box(vec2(uv.x, y), vec2(.07, .1), vec2(.93, .9));
    float lamp = 0., metal = face * .5;
    if (kind < .42) {
      // Drive bays, a lamp on each.
      float n = 12., x = (uv.x - .09) / .82 * n, cell = floor(x);
      float seed = h(vec2(cell + r * 17., id.x + id.y * 9.));
      float beat = step(.45, h(vec2(seed * 91., floor(time * (1.5 + seed * 5.) + seed * 9.))));
      metal += face * box(vec2(fract(x), y), vec2(.1, .2), vec2(.9, .8)) * .55;
      lamp = face * box(vec2(fract(x), y), vec2(.25, .58), vec2(.62, .74)) * step(.3, seed) * mix(.35, 1., beat);
    } else if (kind < .74) {
      // A server with a few status lamps and a grille.
      float x = (uv.x - .1) * 26., cell = floor(x);
      float seed = h(vec2(cell, r + id.x * 5. + id.y));
      float beat = step(.4, h(vec2(seed * 37., floor(time * 2.2 + seed * 11.))));
      lamp = box(vec2(fract(x), y), vec2(.2, .38), vec2(.75, .62)) * step(0., cell) * step(cell, 3.) * mix(.3, 1., beat);
      metal += face * step(.34, uv.x) * (.35 + .35 * step(.5, fract(uv.x * 46.)));
    } else if (kind < .84) {
      // A switch: links that are mostly lit.
      float x = (uv.x - .09) / .82 * 20., cell = floor(x);
      float seed = h(vec2(cell, r * 3. + id.x + id.y));
      lamp = face * box(vec2(fract(x), y), vec2(.2, .3), vec2(.8, .5)) * step(.2, seed) * mix(.5, 1., step(.3, h(vec2(seed, floor(time * 7. * seed)))));
    }
    lamp = mix(lamp, .07, blur);
    metal = mix(metal, .42, blur);
    float post = 1. - box(uv, vec2(.045, 0.), vec2(.955, 1.));
    c = body * (.5 + metal * .85 + post * .5) + LIGHT * (lamp * (.85 + crest * 3.) + glow * (.05 + metal * .3) + crest * .05);
  }
  c = mix(NIGHT * .8, c, fog);
  color = vec4(layer == 0 ? c * 1.15 : c, 1.);
}`;

export interface Camera {
  /** Distance to the window. */
  distance: number;
  /** Where the vanishing point is, from -1 to 1. */
  x: number;
  y: number;
  /** A small step to the side and up, for the pointer. */
  lean: [number, number];
}

/** Returns null when the browser has no WebGL 2. The page then keeps its plain background. */
export function createHall(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext("webgl2", { antialias: true, alpha: false, powerPreference: "low-power" });
  if (!gl) return null;
  const program = gl.createProgram();
  for (const [kind, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(kind);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) console.warn(gl.getShaderInfoLog(shader));
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.warn(gl.getProgramInfoLog(program));
    return null;
  }
  gl.useProgram(program);
  gl.bindVertexArray(gl.createVertexArray());
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
  const at = Object.fromEntries(
    ["eye", "lens", "shift", "end", "layer", "time", "wave"].map((name) => [name, gl.getUniformLocation(program, name)]),
  );
  const END = -13;

  return {
    resize(width: number, height: number) {
      const scale = Math.min(devicePixelRatio, 1.5);
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
      gl.viewport(0, 0, canvas.width, canvas.height);
    },
    draw(camera: Camera, time: number, wave: number) {
      const focal = 1.5;
      gl.uniform3f(at.eye!, camera.lean[0], 1.45 + camera.lean[1], END + camera.distance);
      gl.uniform2f(at.lens!, (focal * canvas.height) / canvas.width, focal);
      gl.uniform2f(at.shift!, camera.x, camera.y);
      gl.uniform1f(at.end!, END);
      gl.uniform1f(at.time!, time);
      gl.uniform1f(at.wave!, wave);
      gl.clearColor(0.019, 0.069, 0.085, 1);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      const layer = (n: number, vertices: number, count: number) => {
        gl.uniform1i(at.layer!, n);
        gl.drawArraysInstanced(gl.TRIANGLES, 0, vertices, count);
      };
      gl.enable(gl.DEPTH_TEST);
      layer(0, 12, 64);
      gl.disable(gl.DEPTH_TEST);
      gl.enable(gl.BLEND);
      layer(1, 6, 1);
      gl.disable(gl.BLEND);
      gl.enable(gl.DEPTH_TEST);
      gl.clear(gl.DEPTH_BUFFER_BIT);
      layer(2, 12, 64);
      layer(3, 6, 28);
    },
  };
}
