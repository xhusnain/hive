#!/bin/sh
input=$(cat)
printf '%s\n' "$input" >> "${HIVE_PROJECT_DIR:-.}/.hook-audit.log"
