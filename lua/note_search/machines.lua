-- Notes that are written on several computers and kept in step by a program
-- like Syncthing: daily notes per machine, and copies made after a conflict.
local M = {}

-- This computer's name for daily notes ([Machine] in note_search's config
-- file), "" if it has none. nil if the name can't be used.
function M.name()
	local ok, process = pcall(vim.system, { "note_search", "machine" }, { text = true })
	if not ok then
		return "" -- not installed
	end
	local result = process:wait()
	if result.code ~= 0 then
		vim.notify("note_search machine: " .. (result.stderr or ""), vim.log.levels.ERROR)
		return nil
	end
	return vim.trim(result.stdout or "")
end

-- Name, without suffix, of this computer's daily note for `date`. nil: don't
-- write, it could be the note of another machine.
function M.day_name(date)
	local name = M.name()
	return name and (name == "" and date or date .. "-" .. name)
end

-- The other daily notes for the day of `file`.
function M.same_day_files(file)
	local dir, base = file:match("^(.*/daily/.*)/([^/]+)%.md$")
	if not dir then
		dir, base = file:match("^(.*/daily)/([^/]+)%.md$")
	end
	local day = base and base:match("^%d%d%d%d%-%d%d%-%d%d")
	if not day or (base ~= day and base:sub(#day + 1, #day + 1) ~= "-") then
		return {}
	end
	local files = {}
	for name in vim.fs.dir(dir) do
		local stem = name:match("^(.+)%.md$")
		if
			stem
			and stem ~= base
			and (stem == day or stem:sub(1, #day + 1) == day .. "-")
			and not stem:find(".sync-conflict-", 1, true)
		then
			table.insert(files, dir .. "/" .. name)
		end
	end
	table.sort(files)
	return files
end

-- Says so if there are other daily notes for the day of the current one.
function M.mention_same_day()
	local files = M.same_day_files(vim.api.nvim_buf_get_name(0))
	if #files > 0 then
		local names = vim.tbl_map(function(file)
			return vim.fn.fnamemodify(file, ":t:r")
		end, files)
		vim.notify("Also this day: " .. table.concat(names, ", ") .. " (:NoteSameDay)", vim.log.levels.INFO)
	end
end

local function choose(items, prompt, label, action)
	if #items == 1 then
		return action(items[1])
	end
	vim.ui.select(items, { prompt = prompt, format_item = label }, function(item)
		if item then
			action(item)
		end
	end)
end

-- Shows another machine's daily note for the day of this one.
function M.same_day()
	local files = M.same_day_files(vim.api.nvim_buf_get_name(0))
	if #files == 0 then
		return vim.notify("There is no other daily note for this day", vim.log.levels.INFO)
	end
	choose(files, "Daily note", function(file)
		return vim.fn.fnamemodify(file, ":t")
	end, function(file)
		vim.cmd("vsplit " .. vim.fn.fnameescape(file))
	end)
end

-- Compares a file with the copy Syncthing made after a conflict.
function M.conflicts()
	local result = vim.system({ "note_search", "conflicts" }, { text = true }):wait()
	if result.code ~= 0 then
		return vim.notify("note_search conflicts: " .. (result.stderr or ""), vim.log.levels.ERROR)
	end
	local pairs_found = {}
	for copy, original in (result.stdout or ""):gmatch("([^\t\n]+)\t([^\n]+)") do
		table.insert(pairs_found, { copy = copy, original = original })
	end
	if #pairs_found == 0 then
		return vim.notify("No conflicts", vim.log.levels.INFO)
	end
	choose(pairs_found, "Conflict", function(pair)
		return pair.copy
	end, function(pair)
		if vim.fn.filereadable(pair.original) == 0 then
			vim.cmd("edit " .. vim.fn.fnameescape(pair.copy))
			return vim.notify(pair.original .. " is gone, only this copy is left", vim.log.levels.WARN)
		end
		vim.cmd("tabedit " .. vim.fn.fnameescape(pair.original))
		vim.cmd("vertical diffsplit " .. vim.fn.fnameescape(pair.copy))
	end)
end

return M
