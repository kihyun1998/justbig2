# justbig2 — Pure Rust JBIG2 Decoder Roadmap

각 Phase/Step은 대응하는 테스트를 통과해야 완료로 간주한다.
테스트: `cargo test --lib` (유닛), `cargo test --test integration` (통합)

---

## Phase 1: 기반 자료구조 & 비트맵

기본 에러 타입, 1BPP 비트맵, 합성 연산을 먼저 만든다.
이후 모든 디코딩 결과가 이 비트맵 위에 그려진다.

### Step 1.1 — 에러 타입

- `Jbig2Error` enum (InvalidData, UnsupportedFeature, InternalError)
- `Result<T> = std::result::Result<T, Jbig2Error>`

**테스트:** `tests::error::error_display`, `error_equality`, `error_is_std_error`

### Step 1.2 — 1BPP 비트맵 (`Jbig2Image`)

- `width`, `height`, `stride` (바이트 단위, 행 패딩)
- `data: Vec<u8>` — MSB-first 패킹
- `new(w, h)` → 0으로 초기화
- `get_pixel(x, y) -> u8`
- `set_pixel(x, y, v)`
- `clear(v)` — 전체 0 또는 1로 채움

**테스트:** `tests::image::new_dimensions`, `get_set_pixel`, `clear_white`, `clear_black`, `out_of_bounds`

### Step 1.3 — 비트맵 합성 (Compose)

5가지 연산자: OR, AND, XOR, XNOR, REPLACE

- `compose(dst, src, x, y, op)` — src를 dst의 (x,y)에 합성
- 경계 클리핑 처리

**테스트:** `tests::image::compose_or`, `compose_and`, `compose_xor`, `compose_xnor`, `compose_replace`, `compose_offset`, `compose_clipping`, `compose_no_overlap`

---

## Phase 2: 비트 리더 & 산술 디코더

JBIG2의 핵심 엔트로피 코딩 엔진.

### Step 2.1 — 비트 리더

- 바이트 스트림에서 MSB-first로 비트 단위 읽기
- `read_bit()`, `read_bits(n)`, `read_byte()`
- 바이트 경계 정렬 `align()`

**테스트:** `tests::bitreader::read_bits_basic`, `read_across_bytes`, `read_byte_aligned`, `read_bits_multi_byte`, `align_to_byte`, `eof_detection`

### Step 2.2 — QM 산술 디코더

- `ArithState` — C/A 레지스터, 바이트-in
- `ArithCx` — 7-bit index + 1-bit MPS 컨텍스트
- `decode(&mut state, &mut cx) -> u8` — 1비트 디코딩
- FF 마커 바이트 스터핑 처리

**테스트:** `tests::arith::decode_known_sequence`, `context_adaptation`, `ff_marker_handling`, `multiple_contexts`, `short_stream`, `single_byte_error`

### Step 2.3 — 산술 정수 디코더 (Annex A.2)

- `ArithIntCtx` — 512개 컨텍스트
- `decode(&mut state, &mut ctx) -> Option<i32>`
- OOB 감지 (None 반환)

**테스트:** `tests::arith_int::decode_integers`, `decode_produces_values_or_oob`, `fresh_context_is_zeroed`

### Step 2.4 — 산술 IAID 디코더 (Annex A.3)

- `ArithIaidCtx::new(code_len)`
- `decode(&mut state, &mut ctx) -> u32`

**테스트:** `tests::arith_iaid::decode_symbol_id`, `decode_symbol_id_deterministic`, `codelen_1`, `codelen_too_large`, `codelen_zero`

---

## Phase 3: 허프만 디코더

### Step 3.1 — 허프만 테이블 구조

- `HuffmanTable` — prefix/range/value 엔트리 배열
- `HuffmanLine { preflen, rangelen, rangelow }`
- OOB / LOW / HIGH 특수 엔트리
- `build_table(lines) -> HuffmanTable`

**테스트:** `tests::huffman::build_standard_table_a`, `build_with_oob`, `all_standard_tables_valid`

### Step 3.2 — 허프만 디코딩

- `HuffmanState` — 비트 위치 추적
- `get(&mut state, table) -> Result<(i32, bool)>` — (값, OOB여부)
- `get_bits(&mut state, n) -> u32`
- `align(&mut state)` — 바이트 경계 정렬

**테스트:** `tests::huffman::decode_table_a_values`, `decode_table_a_second_line`, `decode_oob_signal`, `decode_multiple_values`, `get_bits_basic`, `align_boundary`

### Step 3.3 — 표준 테이블 15종 (Annex B)

- `STANDARD_TABLES: [&[HuffmanLine]; 15]` — Table A(B.1) ~ Table O(B.15)

**테스트:** `tests::huffman::table_b1_known_values`, `table_b4_known_values`, `standard_table_line_counts`

### Step 3.4 — 사용자 정의 허프만 테이블 (세그먼트 타입 53)

- 세그먼트 데이터에서 커스텀 테이블 파싱

**테스트:** `tests::huffman::parse_user_table_basic`, `parse_user_table_with_oob`

---

## Phase 4: 스트림 파싱 & 세그먼트 디스패치

### Step 4.1 — 파일 헤더 파싱

- 8바이트 매직넘버 검증: `97 4A 42 32 0D 0A 1A 0A`
- 플래그: Sequential/Random-access, 페이지 수
- Embedded 모드 (헤더 없음)

**테스트:** `tests::header::parse_valid_header`, `parse_random_access_unknown_pages`, `reject_bad_magic`, `parse_embedded_no_header`, `too_short_returns_none`, `reject_amendment2`

### Step 4.2 — 세그먼트 헤더 파싱

- 세그먼트 번호, 타입, 페이지 연관, 참조 세그먼트, 데이터 길이
- referred-to 세그먼트 목록 파싱

**테스트:** `tests::segment::parse_segment_header`, `parse_with_referred_segments`, `parse_needs_more_data`, `parse_region_segment_info`

### Step 4.3 — 세그먼트 디스패치

- 타입별 핸들러 라우팅 (0, 4, 6, 7, 16, 20, 22, 23, 36, 38, 39, 40, 42, 43, 48~54, 62)
- 디코딩하지 않는 영역(4, 20, 36, 40, 그리고 다른 세그먼트를 참조하는 42, 43)과 컬러 팔레트(54)는 `UnsupportedFeature`, T.88 7.3이 정의하지 않은 타입은 `InvalidData`, 52·53과 necessary가 아닌 62는 스킵 (`docs/map/page-composition.md`)

**테스트:** `tests::segment::dispatch_known_types`, `a_reserved_type_parses_to_no_segment_type`, `tests::decoder::a_region_the_decoder_does_not_decode_is_unsupported`, `an_immediate_refinement_region_referring_to_a_segment_is_unsupported`, `a_region_the_decoder_does_not_decode_outside_its_open_page_is_invalid_data`, `a_reserved_segment_type_is_invalid_data`, `a_profile_code_table_or_unnecessary_extension_is_read_past`, `the_first_of_an_invalid_and_an_unsupported_segment_decides_the_error`


### Step 4.4 — 페이지 관리

- `Page` — 상태 (New → Complete → Returned), 비트맵, 해상도
- 스트라이프 지원 (미지정 높이: 영역이 닿는 행까지 확장, 마지막 end row + 1이 최종 높이, T.88 7.4.9)
- 기본 픽셀 값 (흰색/검은색)
- End of Page / End of Stripe / End of File 처리, T.88 7.4.8–7.4.10 규칙 위반은 `InvalidData` (`docs/map/page-composition.md`)

**테스트:** `tests::page::create_page`, `page_default_pixel`, `stripe_extend`, `page_complete_state`, `page_end_row`, `unknown_height_without_striping_is_invalid_data`, `unknown_height_is_one_past_the_last_end_row`, `first_stripe_may_end_at_the_maximum_stripe_size`, `rows_an_unknown_height_page_grows_by_take_the_default_pixel`, `unknown_height_without_an_end_of_stripe_is_invalid_data`, `region_between_the_last_end_of_stripe_and_the_end_of_page_is_invalid_data`, `end_rows_must_increase_within_the_maximum_stripe_size`, `end_of_stripe_outside_a_known_page_or_on_an_unstriped_page_is_invalid_data`, `region_after_an_end_of_stripe_must_lie_below_its_end_row`, `region_before_an_end_of_stripe_must_lie_on_or_above_its_end_row`, `region_below_the_stripe_an_unknown_height_page_can_reach_is_refused_before_the_page_grows`, `region_below_the_stripe_an_unknown_height_page_can_reach_is_invalid_data`, `rows_a_region_does_not_reach_on_the_page_do_not_count_against_stripes`, `completing_an_unknown_height_page_without_an_end_row_is_invalid_data`, `completing_an_unknown_height_page_above_a_drawn_row_is_invalid_data`, `complete_does_not_cut_drawn_rows`, `end_of_stripe_whose_data_is_not_one_four_byte_value_is_invalid_data`

### Step 4.5 — 디코더 컨텍스트

- `Decoder` — 상태 머신 (6개 상태), 세그먼트 저장, 페이지 관리
- `write(buf)` — 스트리밍 입력
- `finish()` — 입력이 끝났음을 알리고 열린 페이지를 완성 (End of Page가 없는 PDF 스트림, ISO 32000-1 7.4.7)
- `page_out() -> Option<Jbig2Image>` — 완성된 페이지 반환
- 글로벌 컨텍스트 (Embedded 모드용)

- 세그먼트는 페이지 연관(page association)이 가리키는 페이지로 (T.88 7.2.6), Sequential/Random-access 구성은 Annex D
- 한 번 실패한 디코더는 이후 모든 `write`와 `finish`에 같은 오류를 돌려준다

**테스트:** `tests::decoder::sequential_state_machine`, `embedded_mode`, `incremental_write`, `no_page_before_complete`, `each_segment_goes_to_the_page_its_page_association_names`, `segment_acting_on_a_page_outside_its_information_and_end_is_invalid_data`, `second_page_information_for_an_open_page_is_ignored`, `page_information_after_its_end_of_page_is_invalid_data`, `page_segments_not_associated_with_a_page_are_invalid_data`, `dictionary_associated_with_a_page_not_begun_is_kept`, `end_of_file_inside_a_page_is_invalid_data`, `nothing_after_the_end_of_file_is_read_or_kept`, `region_with_a_combination_operator_above_4_is_invalid_data`, `random_access_file_decodes_as_its_sequential_twin`, `an_error_is_returned_by_every_later_write`, `combination_operator_is_checked_before_the_region_is_decoded`, `an_extension_with_the_necessary_bit_is_unsupported`, `a_necessary_extension_without_the_reserved_bit_is_invalid_data`, `an_extension_shorter_than_its_type_field_is_invalid_data`

---

## Phase 5: Generic Region 디코딩

### Step 5.1 — Generic Region 파라미터 파싱

- `GenericRegionParams` — 너비, 높이, 템플릿(0-3), GBAT, TPGD, MMR, EXTTEMPLATE 플래그 (템플릿 0의 EXTTEMPLATE는 `UnsupportedFeature`)

**테스트:** `tests::generic::parse_params`, `stats_size_values`, `exttemplate_is_bit_4_and_lengthens_template_0_at_flags`, `template_0_with_exttemplate_is_unsupported`

### Step 5.2 — Template 0 (16-pixel context)

- 템플릿 픽셀을 한 행 안에서 이어지는 묶음(run)으로 모아, 모든 GBAT 위치를 한 경로로 디코딩

**테스트:** `tests::generic::template0_basic`, `template0_deterministic`, `template0_with_moved_at_pixel`, `zero_width_image`

### Step 5.3 — Template 1, 2, 3

- 각 템플릿 구현 (13/10/10 픽셀 컨텍스트)

**테스트:** `tests::generic::template1_basic`, `template2_basic`, `template3_basic`

### Step 5.4 — TPGD (Typical Prediction)

- 동일 행 스킵 최적화

**테스트:** `tests::generic::tpgd_skip_identical_rows`, `tpgd_all_templates`

### Step 5.5 — Generic Region MMR 모드

- 산술 코딩 대신 MMR로 디코딩 (Phase 6 의존)

**테스트:** `tests::generic::mmr_mode_decode`

---

## Phase 6: MMR (Modified Modified Read) 디코딩

### Step 6.1 — 런-렝스 코드 테이블

- 흰색/검은색 terminating 코드 (0~63)
- Makeup 코드 (64~2560+)
- EOL 마커

**테스트:** `tests::mmr::white_terminating_codes`, `black_terminating_codes`, `makeup_codes`

### Step 6.2 — 2D 디코딩

- Pass / Horizontal / Vertical 모드 (V0, VR1-3, VL1-3)
- 참조 행 기반 디코딩
- EOFB 감지 및 잔여 행 채움

**테스트:** `tests::mmr::decode_simple_page`, `decode_alternating_pattern`, `eofb_fills_remaining_rows`, `consumed_bytes_reported`, `zero_height`, `deterministic`

---

## Phase 7: Refinement Region 디코딩

### Step 7.1 — Refinement Template 0 & 1

- Template 0: 13픽셀 컨텍스트 (영역 4 + 참조 9, T.88 Figure 12)
- Template 1: 10픽셀 컨텍스트 (영역 4 + 참조 6, T.88 Figure 13)
- GRAT adaptive 파라미터: RA1은 Figure 7 범위만, RA2는 어디든

**테스트:** `tests::refinement::template0_refine`, `template1_refine`, `template0_deterministic`, `with_offset`, `stats_size_values`, `annex_h1_symbol_dictionary_refines_figure_h12_a_into_b`, `annex_h1_text_region_refines_figure_h12_b_into_h2`, `decodes_what_the_test_encoder_wrote`, `every_pixel_of_the_region_is_written`, `a_template_above_1_is_invalid_data`, `too_few_contexts_is_an_internal_error`, `ra1_outside_figure_7_is_invalid_data`, `ra1_anywhere_in_figure_7_and_ra2_anywhere_are_accepted`, `grat_is_not_read_by_template_1`

### Step 7.2 — TPGRON (Typical Prediction)

**테스트:** `tests::refinement::tpgron_prediction`, `tpgron_template0`, `tpgron_implicit_value_uniform_ref`, `tpgron_predicts_pixels_whose_reference_neighbourhood_is_uniform`, `tpgron_reads_the_reference_outside_its_bounds_as_0`, `tpgron_decodes_a_pixel_whose_neighbourhood_is_not_uniform`, `tpgron_predicts_rows_in_the_test_encoder_data`, `the_sltp_contexts_are_figures_14_and_15_gathered_as_the_template_is`, `pixels_decoded_in_the_sltp_context_share_it_with_sltp`

### Step 7.3 — 페이지를 정제하는 영역 세그먼트 (42, 43)

- 다른 세그먼트를 참조하지 않으면 영역이 덮는 페이지 부분을 참조 비트맵으로 삼아 정제하고 그 자리를 대체 (T.88 7.4.7.4, 7.4.7.5, `docs/map/refinement-region-decoding.md`)

**테스트:** `tests::decoder::a_refinement_region_reads_the_page_outside_its_area_as_0`, `a_refinement_region_replaces_the_part_of_the_page_it_covers`, `rows_a_page_of_unknown_height_does_not_hold_are_refined_from_its_default_pixel_value`, `a_refinement_region_of_the_page_not_combined_by_replace_is_invalid_data`, `a_reserved_refinement_region_flag_is_invalid_data`, `a_refinement_region_shorter_than_its_header_is_invalid_data`, `a_refinement_region_charges_its_reference_and_its_bitmap`, `a_refinement_region_the_stripe_rules_refuse_leaves_the_page_as_it_was`, `tests::work::a_refinement_region_of_no_width_costs_nothing_per_row`

---

## Phase 8: Symbol Dictionary

### Step 8.1 — 사전 구조 & 관리

- `SymbolDict` — 글리프 이미지 배열
- 사전 상속 (referred-to 세그먼트에서 심볼 가져오기)
- 사전 연결 (`cat`)
- 내보내기 심볼 선택

**테스트:** `tests::symbol_dict::create_empty`, `set_and_get_glyph`, `cat_two_dicts`, `cat_empty_dicts`, `export_symbols`, `export_none`

### Step 8.2 — 파라미터 파싱 & 산술 코딩 경로

- `SymbolDictParams::parse()` — 플래그, SDAT, SDRAT, 심볼 수
- SDHUFF=false 경로, 템플릿 0~3 선택, GBAT
- Refinement aggregation (SDREFAGG)

**테스트:** `tests::symbol_dict::parse_params_arithmetic`, `parse_params_huffman`, `parse_params_with_refagg`

---

## Phase 9: Text Region

### Step 9.1 — 텍스트 영역 파라미터 파싱

- SBHUFF, SBREFINE, TRANSPOSED, REFCORNER, SBCOMBOP
- 스트립 파라미터, 인스턴스 수

**테스트:** `tests::text::parse_params`, `parse_params_transposed`, `parse_params_with_refinement`

### Step 9.2 — 산술 코딩 텍스트 디코딩

- 10개 산술 컨텍스트 (IADT/IAFS/IADS/IAIT/IAID/IARI/...)
- 인스턴스별 글리프 배치 (델타 위치)
- REFCORNER 4종, TRANSPOSED

**테스트:** `tests::text::decode_arithmetic_basic`, `decode_transposed`, `decode_all_refcorners`, `decode_zero_instances`, `decode_multi_dict`

### Step 9.3 — 허프만 코딩 텍스트 디코딩

- 8개 허프만 테이블 (FS/DS/DT/RDW/RDH/RDX/RDY/RSIZE)

**테스트:** `tests::text::each_table_selection_reads_the_codes_annex_b_prints_for_that_table`, `refined_huffman_instances_share_contexts_and_start_on_byte_boundaries`, `the_symbol_id_table_example_of_7_4_3_1_7_gives_the_code_lengths_it_states`, `tests::api::annex_h1_pages_1_and_2_are_figure_h1`

### Step 9.4 — 텍스트 리파인먼트

- SBREFINE=true일 때 배치 시 글리프 정제

**테스트:** `tests::text::decode_with_refinement_flag`

---

## Phase 10: Halftone Region

### Step 10.1 — 패턴 사전 (세그먼트 타입 16)

- 타일 크기 (HDPW×HDPH), 그레이 레벨 수 (GRAYMAX)
- MMR/Arithmetic 디코딩

**테스트:** `tests::halftone::parse_pattern_dict`, `parse_pattern_dict_mmr`, `decode_patterns`

### Step 10.2 — 하프톤 영역 디코딩

- 그리드 배치 (HGW, HGH, HGX, HGY, HRX, HRY) — 8.8 고정소수점 좌표 변환
- HENABLESKIP은 그레이 비트플레인 디코딩(6.6.5.1)에만 쓰이고, 배치는 모든 격자 위치에 그린다 (6.6.5.2, `docs/map/halftone-region-decoding.md`)
- 합성 연산자 적용, 기본 픽셀

**테스트:** `tests::halftone::parse_halftone_region`, `decode_halftone_simple`, `halftone_with_skip_clips_a_pattern_past_the_region`, `halftone_default_pixel`, `a_gray_value_past_the_last_pattern_is_invalid_data`, `a_combination_operator_above_4_is_invalid_data`, `gray_values_fewer_than_the_grid_are_invalid_data`

---

## Phase 11: 통합 & Annex-H 테스트

### Step 11.1 — annex-h.jbig2 디코딩

- ITU-T T.88 Annex H.1 데이터스트림 (`annex-h.jbig2`)
- Full file header → 세그먼트 파싱 → 페이지 출력
- 디코딩 결과 비트맵 해시 검증

**테스트:** `integration::decode_annex_h`, `decode_annex_h_deterministic`, `incremental_annex_h`

### Step 11.2 — Embedded 모드 (PDF 내장)

- 헤더 없는 스트림, 글로벌 심볼 사전
- `Decoder::parse_globals` → `Decoder::set_global_segments` 전달 → `Decoder::take_global_segments`로 되돌려받아 다음 디코더에 전달

**테스트:** `integration::decode_embedded_stream`, `tests::decoder::global_segments_taken_back_from_each_decoder_decode_every_page_of_annex_h1`, `global_segments_taken_back_after_a_failed_decode_still_decode`, `global_segments_loaded_with_set_globals_are_taken_back_too`, `a_decoder_whose_global_segments_were_taken_has_none`, `allocation_limit::global_segments_are_taken_back_without_a_copy`

### Step 11.3 — 에러 복원 & 엣지 케이스

- 잘린 스트림 처리
- 빈 페이지
- 잘못된 매직넘버 에러

**테스트:** `integration::truncated_stream`, `empty_page`, `missing_reference`

---

## Phase 12: 공개 API & 최적화

### Step 12.1 — 공개 API 정리

```rust
pub struct Decoder { /* ... */ }

impl Decoder {
    pub fn new() -> Self;
    pub fn new_embedded(global: GlobalContext) -> Self;
    pub fn write(&mut self, data: &[u8]) -> Result<()>;
    pub fn page(&mut self) -> Option<Page>;
}

pub struct Page {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,  // 1BPP, stride-aligned
    pub stride: u32,
}
```

**테스트:** `tests::api::basic_decode_flow`, `api_embedded_flow`, `decoder_method_page`, `decode_returns_empty_on_no_pages`

### Step 12.2 — 성능 최적화

- Compose 바이트/워드 정렬 최적화
- 벤치마크 (`cargo bench`)

**테스트:** `cargo bench` — decode_annex_h ~26µs, decode_annex_h_byte_by_byte ~29µs

### Step 12.3 — `no_std` 지원

- `#![cfg_attr(not(feature = "std"), no_std)]` + `extern crate alloc`
- `alloc::vec::Vec`, `alloc::string::String` 사용
- `std::error::Error` impl은 `#[cfg(feature = "std")]` 조건부
- feature flag: `default = ["std"]`

**테스트:** `cargo check --no-default-features` (라이브러리 빌드 검증)

---

## 의존성 그래프

```
Phase 1 (비트맵)
  └─→ Phase 2 (산술 디코더)
  │     └─→ Phase 5 (Generic Region)
  │     └─→ Phase 7 (Refinement)
  │     └─→ Phase 8 (Symbol Dict) → Phase 9 (Text)
  │     └─→ Phase 10 (Halftone)
  └─→ Phase 3 (허프만)
  │     └─→ Phase 8, 9, 10
  └─→ Phase 4 (스트림 파싱)
  │     └─→ Phase 11 (통합)
  └─→ Phase 6 (MMR)
        └─→ Phase 5.5, Phase 10
```

## 테스트 실행 가이드

```bash
# 전체 유닛 테스트
cargo test --lib

# 특정 Phase 테스트
cargo test tests::image       # Phase 1
cargo test tests::arith       # Phase 2
cargo test tests::huffman     # Phase 3
cargo test tests::header       # Phase 4
cargo test tests::segment     # Phase 4
cargo test tests::page         # Phase 4
cargo test tests::decoder     # Phase 4
cargo test tests::generic     # Phase 5
cargo test tests::mmr         # Phase 6
cargo test tests::refinement  # Phase 7
cargo test tests::symbol_dict # Phase 8
cargo test tests::text        # Phase 9
cargo test tests::halftone    # Phase 10

# 통합 테스트
cargo test --test integration  # Phase 11

# 벤치마크
cargo bench                    # Phase 12
```
