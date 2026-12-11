-- LocalScript da experiência de teste (StarterPlayerScripts). A saída vai ao log do cliente.
local falhas = 0

local function registrar(caso, operacao, correto, resultado)
    if not correto then
        falhas += 1
    end
    print(string.format("LUARIA_PARENT %s %s %s: %s", caso, operacao, correto and "OK" or "FALHA", resultado))
end

local function testar(caso, objeto, paiEsperado)
    local okTipo, tipo = pcall(typeof, objeto)
    registrar(caso, "typeof", okTipo and tipo == "Instance", tipo)

    -- A leitura protegida contém só a operação que queremos medir.
    local okPai, pai = pcall(function()
        return objeto.Parent
    end)
    if not okPai then
        registrar(caso, "Parent", false, pai)
    elseif pai == nil then
        registrar(caso, "Parent", paiEsperado == nil, "nil")
    else
        registrar(caso, "Parent", pai == paiEsperado, pai == paiEsperado and "pai esperado" or "pai diferente")
    end
end

testar("workspace", workspace, game)
local pasta = Instance.new("Folder")
testar("pasta sem pai", pasta, nil)
pasta.Parent = workspace
testar("pasta com pai", pasta, workspace)
pasta.Parent = nil
testar("pasta desanexada", pasta, nil)
pasta:Destroy()
print(string.format("LUARIA_PARENT_FIM falhas=%d", falhas))
