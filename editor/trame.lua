-- The bundled editor is self-contained and sends no project data over the network.
local api = vim.api
local src, win = api.nvim_get_current_buf(), api.nvim_get_current_win()
local path, exe = api.nvim_buf_get_name(src), vim.env.TRAME_EXE or "trame"
local marks = api.nvim_create_namespace("trame")
local job, view, panel, tick, pending
local stops = {}
vim.bo[src].filetype = "trame"
vim.wo[win].number = true
vim.wo[win].signcolumn = "yes"
local blocks = false
for _,line in ipairs(api.nvim_buf_get_lines(src,0,-1,false)) do
  if line:match("^%s*fn%s+[^=]*{") or line:match("^%s*struct%s+[%w_<>]+%s*{") then
    blocks = true
    break
  end
end
vim.bo[src].commentstring = blocks and "// %s" or "# %s"
vim.cmd([[
syntax keyword TrameKeyword type fn const enum struct case accept reject use for in if else while let mut true false
syntax keyword TrameGuard requires ensures unit env auto pure
syntax match TrameType /\<[A-Z][A-Za-z0-9_]*\>/
syntax match TrameNumber /\<\d\+\(\.\d\+\)\?\>/
highlight default link TrameKeyword Keyword
highlight default link TrameType Type
highlight default link TrameGuard Special
highlight default link TrameNumber Number
highlight default link TrameComment Comment
]])
if blocks then
  vim.cmd([[syntax match TrameComment +//.*$+]])
  vim.cmd([[syntax region TrameString start=+"+ skip=+\\"+ end=+"+]])
  vim.cmd("highlight default link TrameString String")
else
  vim.cmd([[syntax match TrameComment /#.*/]])
end
vim.lsp.start({name = "trame", cmd = {exe, "lsp"}, root_dir = vim.fs.dirname(path)})
local function show(title, rows)
  if not api.nvim_win_is_valid(win) then return end
  if not panel or not api.nvim_win_is_valid(panel) then
    view = api.nvim_create_buf(false, true)
    vim.bo[view].bufhidden = "wipe"
    panel = api.nvim_open_win(view, false, {win=win, split="below", height=math.max(4,math.min(10,math.floor(vim.o.lines/3)))})
    vim.wo[panel].wrap = true
  end
  vim.wo[panel].statusline = " Trame  /  "..title
  vim.bo[view].modifiable = true
  api.nvim_buf_set_lines(view, 0, -1, false, rows)
  vim.bo[view].modifiable = false
  api.nvim_win_set_cursor(panel,{1,0})
  vim.b[src].trame_panel = view
end
local function payload(argv, render)
  if vim.bo[src].modified then return show("Source", {"Enregistrer le fichier avec :w pour lancer le calcul."}) end
  local changed = api.nvim_buf_get_changedtick(src)
  vim.system(argv, {text=true}, vim.schedule_wrap(function(result)
    if not api.nvim_buf_is_valid(src) or changed~=api.nvim_buf_get_changedtick(src) then return end
    if result.code ~= 0 then return show("Erreur",vim.split(result.stderr or "Erreur", "\n")) end
    local ok, obj = pcall(vim.json.decode, result.stdout)
    if ok then render(obj) else show("Résultat",vim.split(result.stdout,"\n")) end
  end))
end
local function command(name, nargs, callback)
  api.nvim_buf_create_user_command(src,"Trame"..name,callback,{nargs=nargs})
end
local function paint(frame)
  api.nvim_buf_clear_namespace(src,marks,0,-1)
  for _, row in pairs(stops) do
    if row <= api.nvim_buf_line_count(src) then
      api.nvim_buf_set_extmark(src,marks,row-1,0,{sign_text="●",sign_hl_group="DiagnosticWarn"})
    end
  end
  if frame then
    api.nvim_buf_set_extmark(src,marks,frame.line-1,0,{line_hl_group="Visual",sign_text="▶",sign_hl_group="DiagnosticInfo"})
    api.nvim_win_set_cursor(win,{frame.line,0})
  end
end
local function event(state)
  if state.error then return show("Erreur",{state.error}) end
  vim.b[src].trame_debug = state
  local rows={"F5 continuer    F9 point d’arrêt    F10 avancer    F11 entrer"}
  if state.result ~= vim.NIL then table.insert(rows,"Résultat  "..state.result) end
  for i, frame in ipairs(state.frames) do
    local values={}
    for _,v in ipairs(frame.locals) do table.insert(values, v.name.." = "..v.value.." ("..v.type..")") end
    table.insert(rows, (i==1 and "▶ " or "  ")..frame.name.." · L"..frame.line.."    "..table.concat(values,", "))
    if not frame.precondition then table.insert(rows, "  Précondition non satisfaite") end
  end
  paint(state.frames[1])
  show("Débogage · "..state.reason,rows)
end
local function stop()
  if job then vim.fn.jobstop(job); job=nil end
end
local function send(op,name)
  if not job then return show("Débogage",{"Lancer :TrameDebug fonction arguments"}) end
  if api.nvim_buf_get_changedtick(src)~=tick then
    stop(); paint(nil)
    return show("Source modifiée",{"Relancer :TrameDebug après l’enregistrement."})
  end
  vim.fn.chansend(job,vim.json.encode({op=op,name=name}).."\n")
end
command("Debug","+",function(o)
  if vim.bo[src].modified then return show("Source",{"Enregistrer le fichier avant de déboguer."}) end
  stop()
  tick=api.nvim_buf_get_changedtick(src)
  pending=""
  job=vim.fn.jobstart(vim.list_extend({exe,"debug",path},o.fargs),{
    on_stdout=function(id,lines)
      if id~=job or not api.nvim_buf_is_valid(src) or tick~=api.nvim_buf_get_changedtick(src) then return end
      lines[1]=pending..lines[1]
      pending=table.remove(lines)
      for _,s in ipairs(lines) do if #s>0 then event(vim.json.decode(s)) end end
    end,
    on_stderr=function(id,lines)
      if id==job and #table.concat(lines)>0 then show("Erreur",lines) end
    end,
    on_exit=function(id) if job==id then job=nil end end
  })
  for n,_ in pairs(stops) do send("break",n) end
  send("status")
end)
command("Break",0,function()
  local n=api.nvim_get_current_line():match("^%s*fn%s+([%w_]+)")
  if not n then return show("Point d’arrêt",{"Placer le curseur sur la définition d’une fonction."}) end
  if stops[n] then stops[n]=nil else stops[n]=api.nvim_win_get_cursor(win)[1] end
  paint(nil)
  if job then send(stops[n] and "break" or "clear",n) end
end)
for _,name in ipairs({"Step","Next","Continue","Restart"}) do
  command(name,0,function() send(name:lower()) end)
end
command("Verify",0,function()
  payload({exe,"verify",path},function(o)
    if o.static then
      show("Vérification",{"Fonctions  "..#o.static.functions,"Instructions  "..o.static.instructions})
      return
    end
    show("Tests",{"Assertions  "..o.assertions,"Observations  "..o.observations,
      "Issues couvertes  "..o.outcomes_covered.." / "..o.outcomes_total,
      "Lectures d’environnement exclues  "..#o.skipped_env})
  end)
end)
command("Context","?",function(o)
  payload(vim.list_extend({exe,"context",path},o.fargs),function(obj)
    local rows={}
    for _,d in ipairs(obj.declarations) do table.insert(rows,"L"..d.line.."  "..(d.source:match("[^\n]+") or "")) end
    show("Impact et dépendances",rows)
  end)
end)
command("Profile","+",function(o)
  local argv={exe,"hotspots",path,o.fargs[1],"1000"}
  for i=2,#o.fargs do table.insert(argv,o.fargs[i]) end
  payload(argv,function(obj)
    local rows={"Interpréteur · "..obj.runs.." passages · médiane "..obj.median_ns.." ns · p95 "..obj.p95_ns.." ns"}
    for _,r in ipairs(obj.functions) do table.insert(rows,string.format("L%d  %-20s  %d étapes  %d ns cumulées",r.line,r.name,r.steps,r.total_ns)) end
    show("Profil",rows)
  end)
end)
for key,name in pairs({F5="Continue",F9="Break",F10="Next",F11="Step",F6="Verify"}) do
  vim.keymap.set("n","<"..key..">","<cmd>Trame"..name.."<cr>",{buffer=src,silent=true})
end
api.nvim_create_autocmd({"BufWipeout","VimLeavePre"},{buffer=src,callback=stop})
vim.wo[win].statusline=" Trame  %f %m %= F6 tests   :TrameDebug   :TrameProfile   :TrameContext   %l:%c "
