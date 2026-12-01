return function() local parts = {} for i = 0, 199999 do parts[#parts + 1] = 'item-' .. i end return #table.concat(parts, ',') end
