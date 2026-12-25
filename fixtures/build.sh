#!/bin/bash
set -e

cd "$(dirname "$0")/dummy-contract"
stellar contract build --locked --optimize=false --manifest-path Cargo.toml
