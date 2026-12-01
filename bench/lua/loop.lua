return function() local total = 0 for i = 0, 999999 do total = total + (i * 2) % 7 end return total end
