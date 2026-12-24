-- Backlinks shown in the note: the heading sections of other notes whose
-- own text links to the current one, drawn as virtual lines under the last
-- line. Virtual lines are never part of the buffer, so they are not saved,
-- not undone and don't mark the buffer modified. The cursor can't enter
-- them; `pick()` opens the same sections in a picker to jump to one.
local M = {}

local ns = vim.api.nvim_create_namespace("note_search_backlinks")

M.config = {
	enabled = true, -- show backlinks when a note is opened
	max_lines = 8, -- text lines shown per section (virtual lines can't be scrolled far)
}

-- buf -> { blocks = {...}, mark = extmark id }
local state = {}

local function notes_dir()
	return vim.fn.resolve(vim.fn.expand(require("note_search").config.notes_dir))
end

--- Absolute path of `buf`'s file if it is a markdown note in the notes directory.
local function note_file(buf)
	local file = vim.api.nvim_buf_get_name(buf)
	if file == "" or not file:match("%.md$") and not file:match("%.markdown$") then
		return nil
	end
	local dir = notes_dir() .. "/"
	-- The file may not exist yet, so resolve its directory only.
	local path = vim.fn.resolve(vim.fn.fnamemodify(file, ":p:h")) .. "/" .. vim.fn.fnamemodify(file, ":t")
	if path:sub(1, #dir) ~= dir then
		return nil
	end
	return path, path:sub(#dir + 1)
end

--- Sections linking to the note `rel` (path relative to the notes directory),
--- from `note_search backlinks --blocks`.
function M.fetch(rel)
	local cmd = require("note_search.search").build_cmd()
	vim.list_extend(cmd, { "backlinks", "--blocks", rel })
	local result = vim.system(cmd, { cwd = notes_dir() }):wait()
	if result.code ~= 0 then
		vim.notify("note_search failed: " .. (result.stderr or ""), vim.log.levels.ERROR)
		return {}
	end
	local json = (result.stdout or ""):match("%[.*%]")
	local ok, blocks = pcall(vim.json.decode, json or "[]")
	return ok and blocks or {}
end

local function crumb(block)
	return (block.breadcrumb:gsub(" > ", " › "))
end

--- Virtual lines for `blocks`: a heading, then per section its location and text.
function M.format(blocks, max_lines)
	local n = #blocks
	local lines = {
		{ { "" } },
		{ { ("─── Linked from %d section%s ───"):format(n, n == 1 and "" or "s"), "NoteSearchBacklinksTitle" } },
	}
	for _, b in ipairs(blocks) do
		table.insert(lines, { { "" } })
		table.insert(lines, { { ("%s:%d"):format(crumb(b), b.start_line), "NoteSearchBacklinksLocation" } })
		local text = vim.split(vim.trim(b.text), "\n", { plain = true })
		if text[1] ~= "" then
			for i, line in ipairs(text) do
				if i > max_lines then
					table.insert(lines, { { "  …", "NoteSearchBacklinksText" } })
					break
				end
				table.insert(lines, { { "  " .. line, "NoteSearchBacklinksText" } })
			end
		end
	end
	return lines
end

--- Draw (or move) the virtual lines under the buffer's last line.
local function place(buf)
	local s = state[buf]
	if not s then
		return
	end
	s.mark = vim.api.nvim_buf_set_extmark(buf, ns, vim.api.nvim_buf_line_count(buf) - 1, 0, {
		id = s.mark,
		virt_lines = s.lines,
	})
end

function M.hide(buf)
	buf = buf or vim.api.nvim_get_current_buf()
	vim.api.nvim_buf_clear_namespace(buf, ns, 0, -1)
	state[buf] = nil
	pcall(vim.api.nvim_del_augroup_by_name, "NoteSearchBacklinks" .. buf)
end

--- Fetch and show the backlinks of the note in `buf`. Returns the number of sections.
function M.show(buf)
	buf = buf or vim.api.nvim_get_current_buf()
	local _, rel = note_file(buf)
	if not rel then
		return 0
	end
	M.hide(buf)
	local blocks = M.fetch(rel)
	if #blocks == 0 then
		return 0
	end
	state[buf] = { blocks = blocks, lines = M.format(blocks, M.config.max_lines) }
	place(buf)
	-- Keep the lines under the last line when lines are added or removed.
	local group = vim.api.nvim_create_augroup("NoteSearchBacklinks" .. buf, { clear = true })
	vim.api.nvim_create_autocmd({ "TextChanged", "TextChangedI" }, {
		group = group,
		buffer = buf,
		callback = function()
			place(buf)
		end,
	})
	vim.api.nvim_create_autocmd("BufWipeout", {
		group = group,
		buffer = buf,
		callback = function()
			state[buf] = nil
		end,
	})
	return #blocks
end

function M.toggle()
	local buf = vim.api.nvim_get_current_buf()
	if state[buf] then
		M.hide(buf)
	elseif not note_file(buf) then
		vim.notify("Buffer is not a note in " .. notes_dir(), vim.log.levels.WARN)
	elseif M.show(buf) == 0 then
		vim.notify("No backlinks")
	end
end

--- Pick one of the sections linking to the current note and open it at its line.
function M.pick()
	local buf = vim.api.nvim_get_current_buf()
	local _, rel = note_file(buf)
	if not rel then
		return vim.notify("Buffer is not a note in " .. notes_dir(), vim.log.levels.WARN)
	end
	local blocks = state[buf] and state[buf].blocks or M.fetch(rel)
	if #blocks == 0 then
		return vim.notify("No backlinks")
	end
	local dir = notes_dir()
	local items = {}
	for _, b in ipairs(blocks) do
		local first = vim.split(vim.trim(b.text), "\n", { plain = true })
		table.insert(items, {
			text = crumb(b) .. "  " .. (first[#first > 1 and 2 or 1] or ""),
			-- Files of other data sources come with their absolute path.
			file = b.filename:sub(1, 1) == "/" and b.filename or dir .. "/" .. b.filename,
			pos = { b.start_line, 0 },
		})
	end
	Snacks.picker.pick({
		title = "Linked from",
		items = items,
		format = "text",
		preview = "file",
		confirm = function(picker, item)
			picker:close()
			if item then
				vim.cmd("edit " .. vim.fn.fnameescape(item.file))
				vim.api.nvim_win_set_cursor(0, { item.pos[1], 0 })
			end
		end,
	})
end

--- The note file named `name` (case, `_`, `-` and space ignored), or nil.
local function find_note(name)
	local function key(s)
		return s:lower():gsub("[-_ ]", " ")
	end
	local want = key(name)
	local cmd = { require("note_search").config.find_command, "--type", "f", "--extension", "md", ".", notes_dir() }
	for _, file in ipairs(vim.fn.systemlist(cmd)) do
		if key(vim.fn.fnamemodify(file, ":t:r")) == want then
			return file
		end
	end
end

--- Open note `name`, or an empty buffer for it when it doesn't exist yet
--- (then only its backlinks show; nothing is written until you save).
--- Without `name`, pick from note names and link targets.
function M.open_page(name)
	if name and name ~= "" then
		local cfg = require("note_search").config
		local file = find_note(name) or (notes_dir() .. "/" .. name .. cfg.suffix)
		return vim.cmd("edit " .. vim.fn.fnameescape(file))
	end
	local search = require("note_search.search")
	local seen, choices = {}, {}
	for n in pairs(search.get_note_names()) do
		seen[n:lower()] = true
		table.insert(choices, n)
	end
	for _, l in ipairs(search.get_links()) do
		if not l:find("://", 1, true) and not seen[l:lower()] then
			seen[l:lower()] = true
			table.insert(choices, l)
		end
	end
	table.sort(choices)
	vim.ui.select(choices, { prompt = "Page" }, function(choice)
		if choice then
			M.open_page(choice)
		end
	end)
end

function M.setup(opts)
	M.config = vim.tbl_deep_extend("force", M.config, opts or {})
	vim.api.nvim_set_hl(0, "NoteSearchBacklinksTitle", { link = "Title", default = true })
	vim.api.nvim_set_hl(0, "NoteSearchBacklinksLocation", { link = "Directory", default = true })
	vim.api.nvim_set_hl(0, "NoteSearchBacklinksText", { link = "Comment", default = true })
	vim.api.nvim_create_autocmd({ "BufReadPost", "BufNewFile" }, {
		group = vim.api.nvim_create_augroup("NoteSearchBacklinksAuto", { clear = true }),
		pattern = { "*.md", "*.markdown" },
		callback = function(args)
			if M.config.enabled then
				M.show(args.buf)
			end
		end,
	})
end

return M
