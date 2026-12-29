-- Run with Neovim --headless and examples/budget.trame or apps/cadence/main.trame.
local function test()
  dofile("editor/trame.lua")
  local src = vim.api.nvim_get_current_buf()
  local function wait_for(predicate)
    assert(vim.wait(10000,predicate,20),"timeout waiting for editor response")
  end
  local function debug_state()
    return vim.b[src].trame_debug or {}
  end
  local function panel_has(needle)
    local panel=vim.b[src].trame_panel
    return panel and table.concat(vim.api.nvim_buf_get_lines(panel,0,-1,false),"\n"):find(needle,1,true)
  end
  wait_for(function()return #vim.lsp.get_clients({bufnr=src})==1 end)
  if vim.api.nvim_buf_get_name(src):match("/cadence/main%.trame$") then
    assert(vim.bo[src].commentstring=="// %s")
    vim.cmd("TrameVerify")
    wait_for(function()return panel_has("Instructions") end)
    vim.cmd("TrameContext median")
    wait_for(function()return panel_has("fn compare_samples") and panel_has("fn main") end)
    assert(#vim.diagnostic.get(src)==0)
    print("Neovim application integration OK")
    return
  end
  assert(vim.bo[src].commentstring=="# %s")
  vim.api.nvim_win_set_cursor(0,{3,0})
  vim.cmd("TrameBreak")
  vim.cmd("TrameDebug frame 12000 4300")
  wait_for(function()return debug_state().reason=="status" end)
  vim.cmd("TrameContinue")
  wait_for(function()return debug_state().reason=="breakpoint" end)
  assert(debug_state().frames[1].name=="remaining")
  assert(panel_has("spent = 4300"))
  vim.cmd("TrameStep")
  wait_for(function()return debug_state().reason=="step" end)
  assert(debug_state().result=="7700")
  vim.cmd("TrameNext")
  wait_for(function()return debug_state().reason=="finished" end)
  vim.cmd("TrameVerify")
  wait_for(function()return panel_has("Assertions") end)
  vim.cmd("TrameProfile frame 12000 4300")
  wait_for(function()return panel_has("1000 passages") end)
  vim.cmd("TrameContext remaining")
  wait_for(function()return panel_has("case frame") end)
  print("Neovim integration OK")
end
local ok,why=pcall(test)
if not ok then
  print(vim.inspect(why))
  vim.cmd("cquit 1")
end
vim.cmd("qa!")
