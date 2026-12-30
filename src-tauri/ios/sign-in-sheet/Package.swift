// swift-tools-version:5.3
// The sign-in sheet for T3 Code on another computer (src/sign_in_sheet.rs),
// built and linked into the Rust library by build.rs on iOS.

import PackageDescription

let package = Package(
  name: "sign-in-sheet",
  platforms: [
    .iOS(.v13)
  ],
  products: [
    .library(
      name: "sign-in-sheet",
      type: .static,
      targets: ["sign-in-sheet"])
  ],
  targets: [
    .target(
      name: "sign-in-sheet",
      path: "Sources")
  ]
)
