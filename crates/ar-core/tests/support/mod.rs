//! 集成测试共用的辅助模块。
//!
//! 每个测试二进制只会用到其中一部分，所以允许未使用项。

#![allow(dead_code)]

pub mod mock_proxy;
pub mod mock_upstream;
