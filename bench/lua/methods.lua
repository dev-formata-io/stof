return function()
  local acc = { total = 0 } function acc:add(x) self.total = self.total + x end
  for i = 0, 999999 do acc:add(i) end return acc.total
end
