-- Script de uso diário: loop que cede (task.wait) e continua tocando o jogador.
local Players = game:GetService("Players")
local lp = Players.LocalPlayer
local hum = lp and lp.Character and lp.Character:FindFirstChildOfClass("Humanoid")
print("L inicio hum=" .. tostring(hum and hum.WalkSpeed))

for i = 1, 3 do
    task.wait(1)
    local ok, err = pcall(function()
        hum.WalkSpeed = 100 + i * 10
    end)
    print("L iter=" .. i .. " speed_ok=" .. tostring(ok) .. " v=" .. tostring(hum and hum.WalkSpeed) .. " err=" .. tostring(err))

    local ok2, obj = pcall(Instance.new, "Folder")
    print("L iter=" .. i .. " new_ok=" .. tostring(ok2) .. " obj=" .. tostring(obj))
end
print("L FIM")
