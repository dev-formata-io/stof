return function() local obj = { counter = 0, step = 3 } for i = 1, 1000000 do obj.counter = obj.counter + obj.step end return obj.counter end
