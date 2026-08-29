#!/bin/bash

set -u

readonly total_answers=2486
readonly volume_path='/Volumes/T7 Shield'
readonly default_results_file="${volume_path}/SQRing-goal12/results/qwen3-embedding-0.6b-v3/answers.jsonl"
readonly results_file="${GOAL12_RESULTS_FILE:-${default_results_file}}"

if [[ "${results_file}" == "${default_results_file}" && ! -d "${volume_path}" ]]; then
  printf 'Error: Goal 12 volume is not mounted at %s\n' "${volume_path}" >&2
  exit 1
fi

if [[ ! -f "${results_file}" ]]; then
  printf 'Error: Goal 12 answers file was not found at %s\n' "${results_file}" >&2
  exit 1
fi

if [[ ! -r "${results_file}" ]]; then
  printf 'Error: Goal 12 answers file is not readable at %s\n' "${results_file}" >&2
  exit 1
fi

if ! completed_answers=$(/usr/bin/osascript -l JavaScript -e '
ObjC.import("Foundation");

function run(argv) {
  var data = $.NSData.dataWithContentsOfFile($(argv[0]));
  if (!data) {
    throw new Error("Unable to read answers file");
  }

  var text = $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding);
  if (!text) {
    throw new Error("Answers file is not valid UTF-8");
  }

  var lines = text.js.split(/\r?\n/);
  var count = 0;

  for (var index = 0; index < lines.length; index++) {
    if (lines[index].trim() === "") {
      continue;
    }

    try {
      JSON.parse(lines[index]);
      count++;
    } catch (error) {
      // A malformed JSONL row is not a completed answer.
    }
  }

  return String(count);
}
' -- "${results_file}"); then
  printf 'Error: could not parse Goal 12 answers at %s\n' "${results_file}" >&2
  exit 1
fi

percentage=$(/usr/bin/awk -v completed="${completed_answers}" -v total="${total_answers}" \
  'BEGIN { printf "%.2f", (completed / total) * 100 }')
modified_at=$(/usr/bin/stat -f '%Sm' -t '%Y-%m-%d %H:%M:%S %Z' "${results_file}") || {
  printf 'Error: could not read modification time for %s\n' "${results_file}" >&2
  exit 1
}

printf '%s/%s answers complete (%s%%)\n' "${completed_answers}" "${total_answers}" "${percentage}"
printf 'Last modified line timestamp: %s\n' "${modified_at}"
