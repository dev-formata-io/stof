return function()
  local items = {} local seed = 42
  for i = 1, 200000 do seed = (seed * 1103515245 + 12345) % 2147483648 items[i] = seed end
  table.sort(items) return items[100001]
end
