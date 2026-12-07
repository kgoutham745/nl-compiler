@module main
@import "math" as math
@require clock

In main:
  Create variable sum = math::add(19, 23).
  Create variable fact5 = math::factorial(5).
  Create variable now = time_now_unix().
  Print "19 + 23 = {sum}".
  Print "5! = {fact5}".
  Print "Current unix timestamp = {now}".
  Assert sum == 42 with message "math::add failed".
  Assert fact5 == 120 with message "math::factorial failed".
