@module main
@require fs_read
@require fs_write

Define a struct Report with lines as Int and status as String.

In main:
  Create variable items = ["alpha", "beta", "gamma"].
  Create variable joined = list_join(items, ", ").
  Create variable target_file = "nl_demo_output.txt".
  Write "Items: {joined}" to file target_file.
  If fs_exists(target_file):
    Create variable count = list_len(items).
    Create variable rep = Report { lines: count, status: "written" }.
    Print "Report status={rep.status}, items={rep.lines}".
  Else:
    Print "Failed to verify output file.".
  End if
