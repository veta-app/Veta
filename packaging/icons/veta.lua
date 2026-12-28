-- Draws Veta's icon in Aseprite: a data table laid like a parquet floor, a wood
-- for each column, whose grain ("veta") draws a V.
--
-- To edit it: File > Scripts > Open Scripts Folder, copy this file there and
-- run it from File > Scripts. It opens as a sprite with a layer per column.
-- To save the PNGs that `render.sh` takes (128 pixels, and a simpler drawing
-- for each size too small for the grain):
--   aseprite -b --script-param out=packaging/icons --script packaging/icons/veta.lua

local SIZE = 128
local FIRST, LAST, ROUND = 5, 122, 27 -- the tile, and its corners
local COL, ROWS = 40, { 30, 30, 29, 29 } -- the cells, each with its seam
local SMALL = { 16, 24, 32, 48 }
local out = app.params["out"]
local floor, sqrt, max, min = math.floor, math.sqrt, math.max, math.min

local function hex(s)
  local n = tonumber(s, 16)
  return app.pixelColor.rgba((n >> 16) & 255, (n >> 8) & 255, n & 255, 255)
end
local function wood(shades)
  local w = {}
  for s in shades:gmatch("%x+") do w[#w + 1] = hex(s) end
  return w
end

-- The woods, from the darkest line to the lit edge. The two of the V have dark
-- rings too: 1 to 3 are only for those, and 4 is the line of the light ones.
local WALNUT = wood "553725 6d4a34 835c43 966d51 a87f61 cdaa8b"
local OAK = wood "42240f 583317 6f431f 8a5529 a86e39 bb8249 cf9a5e deb077 eac391 f9e2b9"
local MAPLE = wood "40291a 543620 6c4829 87603a b58d5f d1af81 e1c69d ebd5b1 f3e2c6 fdf3df"
local SEAM = hex "4a2d1a"

-- The tile: a square with round corners.
local function in_tile(x, y)
  if x < FIRST or x > LAST or y < FIRST or y > LAST then return false end
  local dx = x - max(FIRST + ROUND, min(LAST - ROUND, x))
  local dy = y - max(FIRST + ROUND, min(LAST - ROUND, y))
  return dx * dx + dy * dy <= (ROUND + 0.3) ^ 2
end

-- Chance that is the same on every run: 0 to 1 for a whole x and y.
local function chance(x, y, seed)
  local n = (x * 374761393 + y * 668265263 + seed * 1274126177) & 0xffffffff
  n = ((n ~ (n >> 13)) * 1103515245) & 0xffffffff
  return ((n ~ (n >> 16)) & 0xffff) / 65535
end
-- The same, changing smoothly in between, from -1 to 1.
local function noise(x, y, seed)
  local ix, iy = floor(x), floor(y)
  local fx, fy = x - ix, y - iy
  fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
  local function at(i, j) return chance(ix + i, iy + j, seed) end
  local top = at(0, 0) + (at(1, 0) - at(0, 0)) * fx
  local low = at(0, 1) + (at(1, 1) - at(0, 1)) * fx
  return (top + (low - top) * fy) * 2 - 1
end

-- Grain. `h` rises across the rings, one whole number for each: a sharp dark
-- line, then fading into the light wood of the next. `a` and `b` are the
-- pixel's place across and along the board, for the pores.
local function shade(h, a, b, seed)
  h = h + 0.22 * noise(h * 0.9, 0.5, seed + 7) -- rings of uneven width
  local t, ring = h - floor(h), floor(h)
  local line = 0.13 + 0.09 * chance(ring, 3, seed) + 0.04 * noise(a / 9, b / 17, seed)
  local s
  if t < line then s = 1
  elseif t < line + 0.13 then s = 2
  elseif t < line + 0.33 then s = 3
  elseif t < line + 0.58 then s = 4
  else s = 5 end
  -- Pores: short dashes along the board.
  a, b = floor(a), floor(b)
  local shift = floor(chance(a, 1, seed) * 9)
  if s > 3 and chance(a, (b + shift) // 7, seed + 3) < 0.05 then s = s - 1 end
  return s, ring
end

-- Lines along the board.
local function straight(a, b, step, seed)
  local bend = 3.4 * noise(b / 34, a / 40, seed) + 0.9 * noise(b / 12, a / 14, seed + 1)
  return (a + bend) / step + 20
end

-- The V stands on the seam between the second column and the third. Its outer
-- edge goes from TIP on the seam up RISE pixels and out REACH ones. It is steep
-- at the top and level at the seam, like a U: the rounder, the higher BEND (1
-- would be a V with straight strokes).
local MID, TIP, RISE, REACH, BEND = 84, 118, 86, 36, 1.8
local RING = 7.4 -- a ring's width
local function edge_at(side) return TIP - RISE * (max(0, side) / REACH) ^ BEND end
local points = {}
for i = 0, 48 do points[i] = { i * 1.25, edge_at(i * 1.25) } end

-- How far inside that edge a point is (outside, below 0). As every ring keeps
-- its distance to it, they all bend alike.
local function from_edge(side, y)
  local best = math.huge
  for i = 1, #points do
    local ax, ay = points[i - 1][1], points[i - 1][2]
    local bx, by = points[i][1] - ax, points[i][2] - ay
    local px, py = side - ax, y - ay
    local t = max(0, min(1, (px * bx + py * by) / (bx * bx + by * by)))
    local dx, dy = px - t * bx, py - t * by
    best = min(best, dx * dx + dy * dy)
  end
  return y < edge_at(side) and sqrt(best) or -sqrt(best)
end

-- The shades of the woods at a point.
local function walnut(x, y)
  return (shade(straight(x - FIRST, y, 9, 6), x, y, 2))
end
-- How dark each ring is, from the one that ends at the tip: a dark streak in
-- the wood itself, which draws the V.
local TONES = { [-1] = 1, [0] = 4, 5, 1 }
local SEED = 202 -- the grain's sway, of the many it could have
local function v_board(board)
  return function(x, y)
    -- No tree grows straight: the whole grain sways on its way down. The two
    -- boards share their sway, as if cut from one and opened like a book, so
    -- the strokes meet; each adds a little of its own away from the seam.
    local side = math.abs(x - MID)
    local free = min(1, side / 30)
    local function sways(size, long, wide, n)
      return size * (noise(y / long, side / wide, SEED + n)
        + 0.6 * free * noise(y / long, side / wide, SEED + n + board))
    end
    local h = from_edge(side + sways(3 * min(1, side / 12), 30, 70, 0), y) / RING
    local away = min(1, max(0, math.abs(h - 1.5) - 1.2) / 3)
    h = h + sways(0.12 + 0.4 * away, 34, 26, 10)
    local s, ring = shade(20 - h, side + board * 100 * free, y, 21)
    return max(1, ({ 4, 6, 7, 8, 9 })[s] - (TONES[19 - ring] or 0))
  end
end

-- If a pixel is on a seam, and if it's the first one below a seam.
local function seam(x, y)
  local below = y - FIRST
  for row = 1, #ROWS - 1 do
    below = below - ROWS[row]
    if below == -1 then return true, false end
    if below == 0 then return (x - FIRST) % COL == COL - 1, true end
  end
  return (x - FIRST) % COL == COL - 1, false
end

local function draw(sprite)
  local function layer(name, first, pixel)
    local l = first and sprite.layers[1] or sprite:newLayer()
    l.name = name
    local image = Image(SIZE, SIZE, ColorMode.RGB)
    for y = FIRST, LAST do for x = FIRST, LAST do
      local color = in_tile(x, y) and pixel(x, y)
      if color then image:drawPixel(x, y, color) end
    end end
    sprite:newCel(l, 1, image, Point(0, 0))
  end
  for i, column in ipairs { { "walnut", WALNUT, walnut }, { "oak", OAK, v_board(1) }, { "maple", MAPLE, v_board(2) } } do
    local colors, cut = column[2], column[3]
    layer(column[1], i == 1, function(x, y)
      local on_seam, below_seam = seam(x, y)
      if (x - FIRST) // COL + 1 ~= i or on_seam then return nil end
      -- The mean of nine points in the pixel, for smooth edges.
      local s, rim = 0, #colors
      for a = -1, 1 do for b = -1, 1 do s = s + cut(x + a / 3, y + b / 3) end end
      s = floor(s / 9 + 0.5)
      -- The boards lie flush: the tile's edge is lit, and each board catches a
      -- little light along the seam above it.
      if not in_tile(x, y - 1) then s = rim
      elseif not in_tile(x - 1, y) or below_seam then s = min(rim - 1, s + 1)
      elseif not in_tile(x, y + 1) or not in_tile(x + 1, y) then s = max(1, s - 1) end
      return colors[s]
    end)
  end
  layer("seams", false, function(x, y) return seam(x, y) and SEAM end)
end

-- The small sizes: flat woods and the V, without the grain (and without the
-- seams when there's no room for them).
local function small(size)
  local image = Image(size, size, ColorMode.RGB)
  local margin = size // 32
  local scale = (LAST + 1 - FIRST) / (size - 2 * margin)
  local pc = app.pixelColor
  local N = 8 -- points across a pixel
  local function color(x, y)
    if x < FIRST + COL then return WALNUT[size < 32 and 5 or 4] end
    local colors = x < MID + 0.5 and OAK or MAPLE
    local d = from_edge(math.abs(x - MID - 0.5), y) / RING
    if d > 0.1 and d < 2.1 then return colors[2] end
    -- A ring at each side of the V.
    if size >= 32 and (d > 3.4 and d < 3.9 or d > -1.8 and d < -1.3) then return colors[6] end
    return colors[8]
  end
  local rows = {}
  if size >= 32 then
    for row = 1, 3 do rows[margin + floor(row * (size - 2 * margin) / 4 + 0.5) - 1] = true end
  end
  for py = 0, size - 1 do for px = 0, size - 1 do
    local r, g, b, a = 0, 0, 0, 0
    for i = 0, N - 1 do for j = 0, N - 1 do
      local x = FIRST + (px - margin + (i + 0.5) / N) * scale
      local y = FIRST + (py - margin + (j + 0.5) / N) * scale
      if in_tile(x - 0.5, y - 0.5) then
        local c = color(x, y)
        r, g, b, a = r + pc.rgbaR(c), g + pc.rgbaG(c), b + pc.rgbaB(c), a + 1
      end
    end end
    if a > 0 then
      local shade = a * (rows[py] and 1.35 or 1)
      image:drawPixel(px, py, pc.rgba(floor(r / shade), floor(g / shade), floor(b / shade), floor(255 * a / (N * N))))
    end
  end end
  return image
end

local sprite = Sprite(SIZE, SIZE, ColorMode.RGB)
sprite.filename = "veta.aseprite"
app.transaction(function() draw(sprite) end)
if out then
  local image = Image(SIZE, SIZE, ColorMode.RGB)
  image:drawSprite(sprite, 1)
  image:saveAs(app.fs.joinPath(out, "veta-128.png"))
  sprite:close()
  for _, size in ipairs(SMALL) do
    small(size):saveAs(app.fs.joinPath(out, "veta-" .. size .. ".png"))
  end
end
