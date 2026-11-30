local function map(t, f) local r = {} for i = 1, #t do r[i] = f(t[i]) end return r end
local function filter(t, f) local r = {} for i = 1, #t do if f(t[i]) then r[#r + 1] = t[i] end end return r end
return function()
  local items = {} for i = 0, 49999 do items[#items + 1] = i end
  local doubled = map(items, function(x) return x * 2 end)
  return #filter(doubled, function(x) return x % 4 == 0 end)
end
