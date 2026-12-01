-- runs one benchmark N times, printing each run's time in ms and the result
local work = dofile(arg[1]) local runs = tonumber(arg[2] or '5')
local result
for _ = 1, runs do local t = os.clock() result = work() io.write(string.format('%.3f ', (os.clock() - t) * 1000)) end
print('| ' .. tostring(result))
